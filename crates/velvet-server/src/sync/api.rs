//! The sync protocol's HTTP endpoints, on the core's `Server`.
//!
//! Ported from `taskchampion-sync-server` 0.7.1's `src/api/*.rs`
//! (https://github.com/GothenburgBitFactory/taskchampion-sync-server, MIT
//! license, (c) Dustin J. Mitchell and contributors), from actix-web to axum:
//! same paths, content types, headers, size limit and status codes. Unknown
//! clients are created on their first add-version (upstream's
//! `create_clients = true`).
//!
//! `latest-version-id` isn't in 0.7.1, but is in the protocol TaskChampion
//! 3.2's client speaks. Velvet starts its syncs with it: it tells an account
//! whose synced copy is gone from one with nothing new, which the others don't.
//!
//! The handlers read the client id from the [`SyncClient`] request extension;
//! the gate (`crate::gate`) in front of them decides which ids get that far,
//! and marks writes it refuses with [`WriteBlocked`]. Writes for an account
//! re-check that decision once the body is in (`gate::recheck_write`),
//! holding their client id's lock (`AppState::sync_writes`) shared until they
//! are written, since key rotation may have changed it meanwhile. The memory
//! budget is taken before that lock, never after.
//!
//! The core's storage transactions are `!Send`, so its calls can't be awaited
//! in an axum handler. Each runs on a blocking thread, driven there by
//! `Handle::block_on` (see [`on_core`]). The storage blocks that thread
//! itself and never waits on another blocking task, so a burst larger than
//! the blocking pool queues instead of deadlocking.

use std::future::Future;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use taskchampion_sync_server_core::{
    AddVersionResult, GetVersionResult, NIL_VERSION_ID, ServerError, SnapshotUrgency, VersionId,
};
use tracing::error;
use uuid::Uuid;

use crate::AppState;
use crate::gate::{recheck_write, refuse};

/// The content type of history segments (opaque bytes).
pub(crate) const HISTORY_SEGMENT_CONTENT_TYPE: &str =
    "application/vnd.taskchampion.history-segment";
/// The content type of snapshots (opaque bytes).
pub(crate) const SNAPSHOT_CONTENT_TYPE: &str = "application/vnd.taskchampion.snapshot";
pub(crate) const VERSION_ID_HEADER: &str = "x-version-id";
pub(crate) const CLIENT_ID_HEADER: &str = "x-client-id";
pub(crate) const PARENT_VERSION_ID_HEADER: &str = "x-parent-version-id";
pub(crate) const SNAPSHOT_REQUEST_HEADER: &str = "x-snapshot-request";

/// Most bytes in a history segment or snapshot: 100 MiB.
const MAX_SIZE: usize = 100 * 1024 * 1024;

/// The client id a sync request acts for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SyncClient(pub(crate) Uuid);

/// The account that owns the request's client id. Its other sessions are
/// pushed after an upload.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SyncAccount(pub(crate) i64);

/// The session row that sent a request. Its device isn't pushed about its
/// own upload.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SenderSession(pub(crate) i64);

/// The client id's account has a pending key rotation and this is its old
/// id: add-version and add-snapshot answer `423`, reads pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WriteBlocked;

/// The version id in a path. Read by name, since the session route's
/// `{token}` is a path parameter too.
#[derive(Deserialize)]
struct ParentVersion {
    parent_version_id: VersionId,
}

#[derive(Deserialize)]
struct SnapshotVersion {
    version_id: VersionId,
}

/// Asked for as a parent, this stands for whatever the first version's parent
/// is. An account's history can start with a version that has one: when the
/// synced copy is gone, Taskwarrior goes on from the version it had.
const FIRST_VERSION: VersionId = Uuid::max();

/// The endpoints, relative to where they are mounted.
pub(crate) fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/v1/client/add-version/{parent_version_id}",
            post(add_version),
        )
        .route(
            "/v1/client/get-child-version/{parent_version_id}",
            get(get_child_version),
        )
        .route("/v1/client/add-snapshot/{version_id}", post(add_snapshot))
        .route("/v1/client/snapshot", get(get_snapshot))
        .route("/v1/client/latest-version-id", get(latest_version_id))
}

/// `Cache-Control: no-store, max-age=0` on every response, as upstream.
pub(crate) async fn no_store(mut resp: Response) -> Response {
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    resp
}

/// `POST /v1/client/add-version/{parent}`: the body is a history segment.
/// `200` with `X-Version-Id` (and `X-Snapshot-Request` when a snapshot is
/// wanted), or `409` with the expected parent in `X-Parent-Version-Id`.
#[allow(clippy::too_many_arguments)] // one per axum extractor
async fn add_version(
    State(state): State<Arc<AppState>>,
    Extension(SyncClient(client_id)): Extension<SyncClient>,
    Extension(SyncAccount(account)): Extension<SyncAccount>,
    Extension(SenderSession(sender)): Extension<SenderSession>,
    blocked: Option<Extension<WriteBlocked>>,
    Path(ParentVersion { parent_version_id }): Path<ParentVersion>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if blocked.is_some() {
        return rotation_in_progress();
    }
    if content_type(&headers) != HISTORY_SEGMENT_CONTENT_TYPE {
        return bad_request("Bad content-type");
    }
    let budget = match write_budget(&state, &headers).await {
        Ok(permits) => permits,
        Err(resp) => return resp,
    };
    let body = match read_body(body).await {
        Ok(body) => body,
        Err(resp) => return resp,
    };
    if body.is_empty() {
        return bad_request("Empty body");
    }
    let writes = state.sync_writes.write_for(client_id).await;
    // Pushed after the upload: the account's other sessions, unless this is
    // a rotation's pending id, which only the rotating device uses.
    let push = match recheck_write(&state, account, sender, client_id).await {
        Ok(owner) => owner.client_id == client_id,
        Err(resp) => return resp,
    };

    let core = state.clone();
    let result = on_core_holding((budget, writes), move || async move {
        let server = &core.sync;
        loop {
            return match server
                .add_version(client_id, parent_version_id, body.to_vec())
                .await
            {
                Err(ServerError::NoSuchClient) => {
                    // Create the client and repeat the `add_version` call.
                    let mut txn = server.txn(client_id).await?;
                    txn.new_client(NIL_VERSION_ID).await?;
                    txn.commit().await?;
                    continue;
                }
                other => other,
            };
        }
    })
    .await;

    match result {
        Ok((AddVersionResult::Ok(version_id), urgency)) => {
            // A rotation's pending id has nobody to push.
            if push {
                state.pusher.upload(account, sender);
                state.events.upload(account, sender);
            }
            let mut resp = StatusCode::OK.into_response();
            let headers = resp.headers_mut();
            headers.insert(VERSION_ID_HEADER, header_value(version_id));
            match urgency {
                SnapshotUrgency::None => {}
                SnapshotUrgency::Low => {
                    headers.insert(
                        SNAPSHOT_REQUEST_HEADER,
                        HeaderValue::from_static("urgency=low"),
                    );
                }
                SnapshotUrgency::High => {
                    headers.insert(
                        SNAPSHOT_REQUEST_HEADER,
                        HeaderValue::from_static("urgency=high"),
                    );
                }
            }
            resp
        }
        Ok((AddVersionResult::ExpectedParentVersion(parent_version_id), _)) => (
            StatusCode::CONFLICT,
            [(PARENT_VERSION_ID_HEADER, header_value(parent_version_id))],
        )
            .into_response(),
        Err(e) => server_error(e),
    }
}

/// `GET /v1/client/get-child-version/{parent}`: `200` with the segment and
/// both id headers; `404` if there is no such child (or no such client);
/// `410` if the parent is gone. [`FIRST_VERSION`] gets the first version, if
/// its parent isn't nil.
async fn get_child_version(
    State(state): State<Arc<AppState>>,
    Extension(SyncClient(client_id)): Extension<SyncClient>,
    Path(ParentVersion { parent_version_id }): Path<ParentVersion>,
) -> Response {
    let core = state.clone();
    let result = on_core(move || async move {
        let parent = match parent_version_id {
            FIRST_VERSION => core.sync_storage.first_parent(client_id)?,
            id => Some(id),
        };
        let parent = parent.unwrap_or(FIRST_VERSION);
        core.sync.get_child_version(client_id, parent).await
    })
    .await;
    match result {
        Ok(GetVersionResult::Success {
            version_id,
            parent_version_id,
            history_segment,
        }) => (
            [
                (
                    header::CONTENT_TYPE.as_str(),
                    HeaderValue::from_static(HISTORY_SEGMENT_CONTENT_TYPE),
                ),
                (VERSION_ID_HEADER, header_value(version_id)),
                (PARENT_VERSION_ID_HEADER, header_value(parent_version_id)),
            ],
            history_segment,
        )
            .into_response(),
        Ok(GetVersionResult::NotFound) => {
            (StatusCode::NOT_FOUND, "no such version").into_response()
        }
        Ok(GetVersionResult::Gone) => {
            (StatusCode::GONE, "version has been deleted").into_response()
        }
        // The client can't tell `NotFound` from `NoSuchClient`; either way it
        // adds a version next, which creates the client.
        Err(ServerError::NoSuchClient) => (StatusCode::NOT_FOUND, "no such client").into_response(),
        Err(e) => server_error(e),
    }
}

/// `POST /v1/client/add-snapshot/{version}`: the body is a snapshot. `200`
/// even when the core declines to keep it.
#[allow(clippy::too_many_arguments)] // one per axum extractor
async fn add_snapshot(
    State(state): State<Arc<AppState>>,
    Extension(SyncClient(client_id)): Extension<SyncClient>,
    Extension(SyncAccount(account)): Extension<SyncAccount>,
    Extension(SenderSession(sender)): Extension<SenderSession>,
    blocked: Option<Extension<WriteBlocked>>,
    Path(SnapshotVersion { version_id }): Path<SnapshotVersion>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if blocked.is_some() {
        return rotation_in_progress();
    }
    if content_type(&headers) != SNAPSHOT_CONTENT_TYPE {
        return bad_request("Bad content-type");
    }
    let budget = match write_budget(&state, &headers).await {
        Ok(permits) => permits,
        Err(resp) => return resp,
    };
    let body = match read_body(body).await {
        Ok(body) => body,
        Err(_) => return bad_request("Snapshot over maximum allowed size"),
    };
    if body.is_empty() {
        return bad_request("No snapshot supplied");
    }
    let writes = state.sync_writes.write_for(client_id).await;
    if let Err(resp) = recheck_write(&state, account, sender, client_id).await {
        return resp;
    }
    let core = state.clone();
    let result = on_core_holding((budget, writes), move || async move {
        core.sync
            .add_snapshot(client_id, version_id, body.to_vec())
            .await
    })
    .await;
    match result {
        Ok(()) => StatusCode::OK.into_response(),
        Err(e) => server_error(e),
    }
}

/// `GET /v1/client/snapshot`: `200` with the snapshot and its version in
/// `X-Version-Id`, or `404`.
async fn get_snapshot(
    State(state): State<Arc<AppState>>,
    Extension(SyncClient(client_id)): Extension<SyncClient>,
) -> Response {
    let core = state.clone();
    let result = on_core(move || async move { core.sync.get_snapshot(client_id).await }).await;
    match result {
        Ok(Some((version_id, data))) => (
            [
                (
                    header::CONTENT_TYPE.as_str(),
                    HeaderValue::from_static(SNAPSHOT_CONTENT_TYPE),
                ),
                (VERSION_ID_HEADER, header_value(version_id)),
            ],
            data,
        )
            .into_response(),
        Ok(None) => (StatusCode::NOT_FOUND, "no snapshot").into_response(),
        Err(e) => server_error(e),
    }
}

/// `GET /v1/client/latest-version-id`: `200` with the id in `X-Version-Id`, nil
/// when the account has no versions. `410` when it has only the end of a
/// history: the first version goes on from another, and there is no snapshot. A
/// new device can't get everything from that, and one that has it all fills it
/// in.
async fn latest_version_id(
    State(state): State<Arc<AppState>>,
    Extension(SyncClient(client_id)): Extension<SyncClient>,
) -> Response {
    let core = state.clone();
    let result = on_core(move || async move {
        let client = core.sync.txn(client_id).await?.get_client().await?;
        let Some(client) = client else {
            return Ok(Some(NIL_VERSION_ID));
        };
        let whole = client.snapshot.is_some()
            || client.latest_version_id == NIL_VERSION_ID
            || core.sync_storage.first_parent(client_id)?.is_none();
        Ok(whole.then_some(client.latest_version_id))
    })
    .await;
    match result {
        Ok(Some(id)) => ([(VERSION_ID_HEADER, header_value(id))], "").into_response(),
        Ok(None) => (StatusCode::GONE, "the history is incomplete").into_response(),
        Err(e) => server_error(e),
    }
}

/// Runs a core call on a blocking thread and waits for it. The future is
/// built and polled there, so it needn't be `Send`.
async fn on_core<F, Fut, T>(f: F) -> Result<T, ServerError>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, ServerError>>,
    T: Send + 'static,
{
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || handle.block_on(f()))
        .await
        .map_err(|e| ServerError::Other(anyhow::anyhow!("sync task failed: {e}")))?
}

/// [`on_core`] with `held` (the write's budget permit and client lock) moved
/// into the blocking call: dropped only when the write ends, even if the
/// request is dropped first, so a rotation or delete waiting on the client's
/// lock can't purge under a write that is still running.
async fn on_core_holding<G, F, Fut, T>(held: G, f: F) -> Result<T, ServerError>
where
    G: Send + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, ServerError>>,
    T: Send + 'static,
{
    on_core(move || async move {
        let _held = held;
        f().await
    })
    .await
}

/// The media type without parameters, as actix-web's `content_type()`; `""`
/// if missing.
fn content_type(headers: &HeaderMap) -> &str {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(str::trim)
        .unwrap_or("")
}

/// Takes a write's share of `SYNC_WRITE_BUDGET_MIB` before its body is read:
/// one permit per MiB of `Content-Length` (at least one, at most the whole
/// budget), or the whole budget when the length isn't declared. `503 busy`
/// with `Retry-After: 5` if they don't come free within `permit_wait`.
async fn write_budget(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<tokio::sync::OwnedSemaphorePermit, Response> {
    const MIB: u64 = 1024 * 1024;
    let budget = state.cfg.limits.sync_write_budget_mib;
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let permits = match declared {
        Some(len) => u32::try_from(len.div_ceil(MIB).max(1))
            .unwrap_or(u32::MAX)
            .min(budget),
        None => budget,
    };
    let wait = state.cfg.limits.permit_wait;
    match tokio::time::timeout(wait, state.write_budget.clone().acquire_many_owned(permits)).await {
        Ok(Ok(permit)) => Ok(permit),
        Ok(Err(_)) => Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Err(_) => {
            let mut resp = (StatusCode::SERVICE_UNAVAILABLE, "busy").into_response();
            resp.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
            Err(resp)
        }
    }
}

/// The whole body, or a `400` past [`MAX_SIZE`] (or if reading it fails).
async fn read_body(body: Body) -> Result<Bytes, Response> {
    axum::body::to_bytes(body, MAX_SIZE)
        .await
        .map_err(|_| bad_request("overflow"))
}

fn header_value(id: Uuid) -> HeaderValue {
    // A hyphenated UUID is always a valid header value.
    HeaderValue::from_str(&id.to_string()).expect("a UUID is a valid header value")
}

fn rotation_in_progress() -> Response {
    refuse(StatusCode::LOCKED, "rotation_in_progress")
}

fn bad_request(msg: &'static str) -> Response {
    (StatusCode::BAD_REQUEST, msg).into_response()
}

/// `NoSuchClient` is a `404`; anything else is logged and a `500`.
fn server_error(e: ServerError) -> Response {
    match e {
        ServerError::NoSuchClient => (StatusCode::NOT_FOUND, "no such client").into_response(),
        ServerError::Other(e) => {
            error!(error = %format!("{e:#}"), "sync request failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_type(v: &'static str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(v));
        h
    }

    /// A dropped request must not free its client's lock while the blocking
    /// write still runs: rotation and delete would purge under it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_write_still_holds_the_clients_lock_until_it_ends() {
        use std::time::Duration;
        let locks = Arc::new(crate::locks::ClientLocks::default());
        let client = Uuid::new_v4();
        let guard = locks.write_for(client).await;
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let (started_tx, started) = tokio::sync::oneshot::channel::<()>();
        let request = tokio::spawn(on_core_holding(guard, move || async move {
            let _ = started_tx.send(());
            let _ = wait.await;
            Ok(())
        }));
        started.await.unwrap();
        // The request is dropped (the client went away) mid-write.
        request.abort();
        let _ = request.await;
        let l = locks.clone();
        let mut rotation = tokio::spawn(async move { l.exclusive(&[client]).await.len() });
        assert!(
            tokio::time::timeout(Duration::from_millis(200), &mut rotation)
                .await
                .is_err(),
            "exclusive got the id while the write still ran"
        );
        release.send(()).unwrap();
        let got = tokio::time::timeout(Duration::from_secs(5), rotation)
            .await
            .expect("exclusive proceeds once the write ends")
            .unwrap();
        assert_eq!(got, 1);
    }

    #[test]
    fn content_type_drops_parameters() {
        assert_eq!(content_type(&HeaderMap::new()), "");
        assert_eq!(
            content_type(&with_type(SNAPSHOT_CONTENT_TYPE)),
            SNAPSHOT_CONTENT_TYPE
        );
        assert_eq!(
            content_type(&with_type("application/vnd.taskchampion.snapshot ; x=1")),
            SNAPSHOT_CONTENT_TYPE
        );
    }
}
