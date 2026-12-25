//! Key rotation: a device moves the account to a new client id, under a new
//! key. All three calls need a device session and the password.
//!
//! - `POST rotate/begin {password}` → `{pending_client_id}`: reserves a new
//!   client id that the gate accepts for this session only, and write-blocks
//!   the old one. A rotation already pending is replaced and its rows
//!   purged.
//! - The device uploads everything under the pending id.
//! - `POST rotate/commit {password}` → `{client_id, key_format}`, by the
//!   session that began it: the account takes the pending id, every other
//!   session is revoked, and the old id's rows are purged. `409 no_rotation`
//!   if this session has no pending rotation, `409 rotation_incomplete` if
//!   nothing was uploaded.
//! - `POST rotate/abort {password}` → `204`, from any device of the
//!   account: purges the pending id's rows and forgets the rotation.
//!
//! Each holds the account's client id and its pending rotation id exclusively
//! ([`lock_account`], on [`AppState::sync_writes`]) while it changes the
//! rotation and purges, so a sync write that passed the gate earlier can't
//! land on either id afterwards (`sync::api` re-checks under the id's shared
//! lock). Writes to other accounts go on meanwhile.
//!
//! Every sweep retries the purges noted in `pending_purges`. A commit notes the
//! old id in its own transaction, before purging; abort and delete note an id
//! when its purge fails ([`purge_or_defer`]).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::OwnedRwLockWriteGuard;
use tracing::error;
use uuid::Uuid;

use super::api::{
    ApiError, ApiResult, Caller, KEY_FORMAT, blocking, check_password, device_caller, json,
    new_client_id, no_content, read_json,
};
use super::db::Account;
use crate::signout::{Notice, session_ids};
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

/// Like [`purge`], for an id nothing owns any more: if the purge fails, the
/// id goes into `pending_purges` (`reason`: `delete`, `rotation` or
/// `unconfirmed`) for the sweeper to retry, and this succeeds. An error only
/// if the id can't be noted either.
async fn purge_or_defer(
    state: &AppState,
    client: Uuid,
    reason: &'static str,
) -> Result<(), ApiError> {
    if purge(state, client).await.is_err() {
        state
            .db
            .add_pending_purge(client, reason, state.now_ms())
            .await?;
    }
    Ok(())
}

/// The ids an account's operations touch: its client id and its pending
/// rotation id, sorted. Empty if the account is gone.
async fn account_ids(state: &AppState, account_id: i64) -> Result<Vec<Uuid>, ApiError> {
    let Some(account) = state.db.account_by_id(account_id).await? else {
        return Ok(Vec::new());
    };
    let mut ids = vec![account.client_id];
    ids.extend(
        state
            .db
            .rotation(account_id)
            .await?
            .map(|r| r.pending_client_id),
    );
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

/// Exclusive locks on the account's client id and pending rotation id, for
/// rotation, delete and the sweeper. The ids are read, locked, and read
/// again; if a rotation moved them meanwhile the lock is retried, so the
/// guards held are the ids the account has now. Every operation that changes
/// the ids takes the account's client id, so they run one at a time. No
/// guards if the account is gone. Take no other client lock first.
pub(crate) async fn lock_account(
    state: &AppState,
    account_id: i64,
) -> Result<Vec<OwnedRwLockWriteGuard<()>>, ApiError> {
    loop {
        let ids = account_ids(state, account_id).await?;
        let guards = state.sync_writes.exclusive(&ids).await;
        if account_ids(state, account_id).await? == ids {
            return Ok(guards);
        }
    }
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

/// Under the account's locks: the account as it is now, if it still exists and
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
    let _writes = lock_account(&state, account).await?;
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
    // Under the locks nothing else can begin; purged above.
    debug_assert_eq!(previous, replaced.map(|r| r.pending_client_id));
    json(StatusCode::OK, json!({ "pending_client_id": pending }))
}

pub(super) async fn commit(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let account = caller.account.id;
    let _writes = lock_account(&state, account).await?;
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
    let ids = session_ids(&state, account, caller.session.id, None).await?;
    let notice = Notice::prepare(&state, ids).await;
    let committed = state
        .db
        .commit_rotation(account, caller.session.id, state.now_ms())
        .await?;
    let Some((old, new)) = committed else {
        // Refused: no rotation, or the rotating session was revoked after
        // `current()` (revokes don't take the locks).
        current(&state, &caller).await?;
        return Err(conflict("no_rotation"));
    };
    notice.send(&state);
    // The account has moved, and the commit noted the old id for the sweeper:
    // if the purge fails or the server stops here, a sweep does it. The answer
    // stays a success so the device moves too.
    if purge(&state, old).await.is_ok() {
        let _ = state.db.remove_pending_purge(old).await;
    }
    json(
        StatusCode::OK,
        json!({ "client_id": new, "key_format": KEY_FORMAT }),
    )
}

pub(super) async fn abort(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let account = caller.account.id;
    let _writes = lock_account(&state, account).await?;
    current(&state, &caller).await?;
    if let Some(r) = state.db.rotation(account).await? {
        // A failed purge is noted before the row goes, and retried by the
        // sweeper.
        purge_or_defer(&state, r.pending_client_id, "rotation").await?;
        state.db.delete_rotation(account).await?;
    }
    no_content()
}

/// `POST delete {password}` -> `204`, from a device. Purges the account's
/// client id and any pending rotation id (both attempted), then deletes the
/// account and with it its sessions, registrations and tokens. A purge that
/// fails is noted in `pending_purges` and retried by the sweeper; the
/// account is deleted either way.
pub(super) async fn delete(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let caller = authorize(&state, req).await?;
    let _writes = lock_account(&state, caller.account.id).await?;
    let fresh = current(&state, &caller).await?;
    let ids = session_ids(&state, fresh.id, caller.session.id, None).await?;
    let notice = Notice::prepare(&state, ids).await;
    purge_and_delete(&state, &fresh).await?;
    notice.send(&state);
    no_content()
}

/// Purges `account`'s client id and any pending rotation id (both
/// attempted), then deletes the account. A purge that fails is noted in
/// `pending_purges` for the sweeper, not left to the caller. Call it holding
/// [`lock_account`]'s guards, with `account` read under them (the API's
/// `delete`, the operator's `admin delete`).
pub(crate) async fn purge_and_delete(state: &AppState, account: &Account) -> Result<(), ApiError> {
    purge_account_data(state, account, "delete").await?;
    state.db.delete_account(account.id).await?;
    Ok(())
}

/// Purges `account`'s client id and any pending rotation id, attempting
/// both through [`purge_or_defer`] (`reason` is what a pending purge is
/// noted as); an error only if a failed purge couldn't be noted. Under
/// [`lock_account`]'s guards, as [`purge_and_delete`].
pub(crate) async fn purge_account_data(
    state: &AppState,
    account: &Account,
    reason: &'static str,
) -> Result<(), ApiError> {
    let pending = state
        .db
        .rotation(account.id)
        .await?
        .map(|r| r.pending_client_id);
    let current = purge_or_defer(state, account.client_id, reason).await;
    let pending = match pending {
        Some(id) => purge_or_defer(state, id, reason).await,
        None => Ok(()),
    };
    current.and(pending)
}
