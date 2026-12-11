//! Key rotation: a device moves the account to a new client id, under a new
//! key. All three calls need a device session and the password.
//!
//! - `POST rotate/begin {password}` → `{pending_client_id}`: reserves a new
//!   client id that the gate accepts for this session only, and write-blocks
//!   the old one. A rotation already pending is replaced and its rows
//!   purged.
//! - The device uploads everything under the pending id.
//! - `POST rotate/commit {password}` → `{client_id, key_format}`, by the
//!   session that began it: the account takes the pending id and key format
//!   2 with Taskwarrior off, every other session is revoked, and the old
//!   id's rows are purged. `409 no_rotation` if this session has no pending
//!   rotation, `409 rotation_incomplete` if nothing was uploaded.
//! - `POST rotate/abort {password}` → `204`, from any device of the
//!   account: purges the pending id's rows and forgets the rotation.
//!
//! Each holds [`AppState::sync_writes`] exclusively while it changes the
//! rotation and purges, so a sync write that passed the gate earlier can't
//! land on an id afterwards (`sync::api` re-checks under the shared lock).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::json;
use tracing::error;
use uuid::Uuid;

use super::api::{
    ApiError, ApiResult, Caller, KEY_FORMAT, blocking, check_password, device_caller, json,
    new_client_id, no_content, read_json,
};
use super::db::Account;
use crate::{AppState, short};

#[derive(Deserialize)]
struct PasswordOnly {
    password: String,
}

/// A device session that gave the account's password.
async fn authorize(state: &AppState, req: Request) -> Result<Caller, ApiError> {
    let (parts, body) = req.into_parts();
    let caller = device_caller(state, &parts.headers).await?;
    let body: PasswordOnly = read_json(body).await?;
    check_password(state, &parts, &caller.account, body.password).await?;
    Ok(caller)
}

/// Deletes `client`'s sync rows. A failure is logged with the id's
/// [`short`] tag (`admin orphans` lists the id itself).
async fn purge(state: &AppState, client: Uuid) -> Result<(), ApiError> {
    let storage = state.sync_storage.clone();
    blocking(move || storage.purge(client)).await?.map_err(|e| {
        error!(client = %short(&client), error = %format!("{e:#}"), "purging sync data failed");
        ApiError::internal()
    })
}

async fn has_versions(state: &AppState, client: Uuid) -> Result<bool, ApiError> {
    let storage = state.sync_storage.clone();
    blocking(move || storage.has_versions(client))
        .await?
        .map_err(|e| {
            error!(error = %format!("{e:#}"), "rotation: reading the sync database failed");
            ApiError::internal()
        })
}

/// Under the write lock: the account as it is now, if it still exists and
/// the caller's session is still one of its sessions and it is not disabled
/// (`403 account_disabled`; the caller check already refuses that, this is
/// defence in depth for an account disabled meanwhile). A rotation commit that
/// finished after `authorize` may have changed the client id and revoked the
/// session; the caller then gets `401 signed_out`.
async fn current(state: &AppState, caller: &Caller) -> Result<Account, ApiError> {
    let signed_out = || ApiError::new(StatusCode::UNAUTHORIZED, "signed_out");
    let account = state
        .db
        .account_by_id(caller.account.id)
        .await?
        .ok_or_else(signed_out)?;
    if account.disabled {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "account_disabled"));
    }
    let sessions = state.db.sessions(account.id).await?;
    if sessions.iter().any(|s| s.id == caller.session.id) {
        Ok(account)
    } else {
        Err(signed_out())
    }
}

fn conflict(code: &'static str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, code)
}

pub(super) async fn begin(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let account = caller.account.id;
    let _writes = state.sync_writes.write().await;
    current(&state, &caller).await?;
    // The replaced rotation's rows go first: if purging fails, its row
    // stays, and the next begin or an abort purges again.
    let replaced = state.db.rotation(account).await?;
    if let Some(r) = &replaced {
        purge(&state, r.pending_client_id).await?;
    }
    let pending = new_client_id();
    let previous = state
        .db
        .begin_rotation(account, pending, caller.session.id, state.now_ms())
        .await?;
    // Under the lock nothing else can begin; purged above.
    debug_assert_eq!(previous, replaced.map(|r| r.pending_client_id));
    json(StatusCode::OK, json!({ "pending_client_id": pending }))
}

pub(super) async fn commit(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let account = caller.account.id;
    let _writes = state.sync_writes.write().await;
    current(&state, &caller).await?;
    let rotation = state
        .db
        .rotation(account)
        .await?
        .filter(|r| r.session_id == caller.session.id)
        .ok_or_else(|| conflict("no_rotation"))?;
    if !has_versions(&state, rotation.pending_client_id).await? {
        return Err(conflict("rotation_incomplete"));
    }
    let committed = state
        .db
        .commit_rotation(account, caller.session.id, KEY_FORMAT)
        .await?;
    let Some((old, new)) = committed else {
        // Refused: no rotation, or the rotating session was revoked after
        // `current()` (revokes don't take the lock).
        current(&state, &caller).await?;
        return Err(conflict("no_rotation"));
    };
    // The account has moved; a failed purge is logged (`purge`), not
    // undone, and the answer stays a success so the device moves too.
    let _ = purge(&state, old).await;
    json(
        StatusCode::OK,
        json!({ "client_id": new, "key_format": KEY_FORMAT }),
    )
}

pub(super) async fn abort(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let account = caller.account.id;
    let _writes = state.sync_writes.write().await;
    current(&state, &caller).await?;
    if let Some(r) = state.db.rotation(account).await? {
        // Purged before the row goes, so a failure can be retried.
        purge(&state, r.pending_client_id).await?;
        state.db.delete_rotation(account).await?;
    }
    no_content()
}

/// `POST delete {password}` -> `204`, from a device. Purges the account's
/// client id and any pending rotation id (both attempted), then deletes the
/// account and with it its sessions, registrations and tokens. If a purge
/// fails the account stays and the call can be retried.
pub(super) async fn delete(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let _writes = state.sync_writes.write().await;
    let fresh = current(&state, &caller).await?;
    purge_and_delete(&state, &fresh).await?;
    no_content()
}

/// Purges `account`'s client id and any pending rotation id (both
/// attempted), then deletes the account. If a purge fails the account stays,
/// so it can be retried. Call it holding [`AppState::sync_writes`]
/// exclusively, with `account` read under it (the API's `delete`, the
/// operator's `admin delete`).
pub(crate) async fn purge_and_delete(state: &AppState, account: &Account) -> Result<(), ApiError> {
    purge_account_data(state, account).await?;
    state.db.delete_account(account.id).await?;
    Ok(())
}

/// Purges `account`'s client id and any pending rotation id, attempting
/// both; an error if either failed. Under [`AppState::sync_writes`]
/// exclusively, as [`purge_and_delete`].
pub(crate) async fn purge_account_data(
    state: &AppState,
    account: &Account,
) -> Result<(), ApiError> {
    let pending = state
        .db
        .rotation(account.id)
        .await?
        .map(|r| r.pending_client_id);
    let current = purge(state, account.client_id).await;
    let pending = match pending {
        Some(id) => purge(state, id).await,
        None => Ok(()),
    };
    current.and(pending)
}
