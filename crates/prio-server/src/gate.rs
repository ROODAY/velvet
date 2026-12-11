//! The gate in front of the sync protocol (`sync::api`). Every sync request
//! passes one of two checks, and nothing else reaches the handlers:
//!
//! - the session route, `<prefix>/s/{token}/v1/client/*` ([`session`]): the
//!   token is a live session of an enabled account, and `X-Client-Id` is
//!   that account's client id, or its pending rotation id when this session
//!   began the rotation;
//! - the plain route, `<prefix>/v1/client/*` ([`plain`]): `X-Client-Id` is
//!   an enabled account's with Allow Taskwarrior on, or (`ALLOW_ANY_CLIENT`,
//!   tests only) an id no account owns, neither as its client id nor as a
//!   pending rotation id.
//!
//! While email confirmation is on, both routes refuse an unconfirmed
//! account with `403 email_unconfirmed`; decoys (their sessions, and their
//! client ids on the plain route) get the same answer always.
//!
//! On either route, while the account has a pending rotation whose session
//! is still live, its old client id is marked [`WriteBlocked`]. (Once the
//! rotating session is gone nobody can finish the rotation, so it no longer
//! blocks; its row waits for a begin, abort or delete to purge it.)
//! Refusals are JSON `{"error": "<code>"}`.
//!
//! [`log_request`] logs every request with any `/s/<token>/` path segment
//! redacted.

use std::sync::Arc;

use axum::extract::{RawPathParams, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tracing::{debug, error};
use uuid::Uuid;

use crate::AppState;
use crate::accounts::db::{Account, DbError, Lookup};
use crate::accounts::scopes::Scopes;
use crate::sync::api::{CLIENT_ID_HEADER, SenderSession, SyncAccount, SyncClient, WriteBlocked};

/// The session route's path parameter.
const TOKEN_PARAM: &str = "token";

/// `status` with a JSON body.
pub(crate) fn json_response(status: StatusCode, body: serde_json::Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

/// A refusal: `status` with `{"error": code}`.
pub(crate) fn refuse(status: StatusCode, code: &'static str) -> Response {
    json_response(status, serde_json::json!({ "error": code }))
}

/// `403 {"error": "missing_scope", "scope": <name>}` for a session without
/// `scope` (one scope).
pub(crate) fn missing_scope(scope: Scopes) -> Response {
    let name = scope.names().first().copied().unwrap_or("");
    json_response(
        StatusCode::FORBIDDEN,
        serde_json::json!({ "error": "missing_scope", "scope": name }),
    )
}

/// `X-Client-Id` as upstream reads it: missing or not a UUID is a `400`.
fn client_id(req: &Request) -> Result<Uuid, Response> {
    req.headers()
        .get(CLIENT_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "bad x-client-id").into_response())
}

fn db_failed(e: DbError) -> Response {
    error!(error = %e, "gate: database failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Passes the request on as `client`'s (of `account`, if an account owns
/// it), write-blocked if `blocked`.
async fn pass(
    mut req: Request,
    next: Next,
    client: Uuid,
    account: Option<i64>,
    blocked: bool,
) -> Response {
    req.extensions_mut().insert(SyncClient(client));
    if let Some(account) = account {
        req.extensions_mut().insert(SyncAccount(account));
    }
    if blocked {
        req.extensions_mut().insert(WriteBlocked);
    }
    next.run(req).await
}

/// The session route's check.
pub(crate) async fn session(
    State(state): State<Arc<AppState>>,
    params: RawPathParams,
    req: Request,
    next: Next,
) -> Response {
    let client = match client_id(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let token = params
        .iter()
        .find(|(k, _)| *k == TOKEN_PARAM)
        .map(|(_, v)| v)
        .unwrap_or("");
    let now = state.now_ms();
    let (session, account) = match state.db.lookup_session(token, now).await {
        Ok(Some(Lookup::Real(session, account))) => (session, account),
        // A decoy never syncs, whatever client id it names.
        Ok(Some(Lookup::Decoy(_))) => return refuse(StatusCode::FORBIDDEN, "email_unconfirmed"),
        Ok(None) => return refuse(StatusCode::UNAUTHORIZED, "signed_out"),
        Err(e) => return db_failed(e),
    };
    if account.disabled {
        return refuse(StatusCode::FORBIDDEN, "account_disabled");
    }
    if state.unconfirmed(&account) {
        return refuse(StatusCode::FORBIDDEN, "email_unconfirmed");
    }
    // Every session has `sync` (`Db::create_session`); checked all the same,
    // with the account API's refusal.
    if !session.scopes.contains(Scopes::SYNC) {
        return missing_scope(Scopes::SYNC);
    }
    let rotation = match state.db.live_rotation(account.id, now).await {
        Ok(r) => r,
        Err(e) => return db_failed(e),
    };
    let blocked = if client == account.client_id {
        rotation.is_some()
    } else if rotation.is_some_and(|r| {
        r.pending_client_id == client
            && r.account_id == session.account_id
            && r.session_id == session.id
    }) {
        false
    } else {
        return refuse(StatusCode::FORBIDDEN, "wrong_client");
    };
    if let Err(e) = state.db.touch_session(session.id, now).await {
        return db_failed(e);
    }
    let mut req = req;
    req.extensions_mut().insert(SenderSession(session.id));
    pass(req, next, client, Some(account.id), blocked).await
}

/// The gate's check again, for a write about to land: the gate ran before
/// the body arrived, and since then the account may have been disabled, the
/// sending session revoked (`403 account_disabled`, `401 signed_out`), or a
/// rotation begun, replaced or committed. `client` must still be
/// `account`'s id with no live rotation pending (else `423
/// rotation_in_progress`), or the pending id of a live rotation `sender`
/// began. Otherwise `403 wrong_client` on the session route, `401
/// sign_in_required` on the plain one (no `sender`), as the gate would
/// answer now. Returns the account as it is now. Call it holding
/// `AppState::sync_writes` shared, until the write is done.
pub(crate) async fn recheck_write(
    state: &AppState,
    account: i64,
    sender: Option<i64>,
    client: Uuid,
) -> Result<Account, Response> {
    let refused = || match sender {
        Some(_) => refuse(StatusCode::FORBIDDEN, "wrong_client"),
        None => refuse(StatusCode::UNAUTHORIZED, "sign_in_required"),
    };
    let Some(owner) = state.db.account_by_id(account).await.map_err(db_failed)? else {
        return Err(refused());
    };
    if owner.disabled {
        return Err(refuse(StatusCode::FORBIDDEN, "account_disabled"));
    }
    let now = state.now_ms();
    if let Some(sender) = sender
        && !state
            .db
            .session_live(sender, now)
            .await
            .map_err(db_failed)?
    {
        return Err(refuse(StatusCode::UNAUTHORIZED, "signed_out"));
    }
    let rotation = state
        .db
        .live_rotation(account, now)
        .await
        .map_err(db_failed)?;
    if client == owner.client_id {
        return match rotation {
            None => Ok(owner),
            Some(_) => Err(refuse(StatusCode::LOCKED, "rotation_in_progress")),
        };
    }
    match rotation {
        Some(r) if r.pending_client_id == client && Some(r.session_id) == sender => Ok(owner),
        _ => Err(refused()),
    }
}

/// The plain (Taskwarrior) route's check.
pub(crate) async fn plain(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let client = match client_id(&req) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let owner: Option<Account> = match state.db.account_by_client_id(client).await {
        Ok(a) => a,
        Err(e) => return db_failed(e),
    };
    // A decoy's id answers as an unconfirmed account's would, flag or not:
    // otherwise the answer tells a taken address from a free one.
    if owner.is_none() {
        match state.db.is_decoy_client(client).await {
            Ok(true) => return refuse(StatusCode::FORBIDDEN, "email_unconfirmed"),
            Ok(false) => {}
            Err(e) => return db_failed(e),
        }
    }
    match owner {
        Some(account) if account.disabled => refuse(StatusCode::FORBIDDEN, "account_disabled"),
        Some(account) if state.unconfirmed(&account) => {
            refuse(StatusCode::FORBIDDEN, "email_unconfirmed")
        }
        Some(account) if account.allow_taskwarrior => {
            let blocked = match state.db.live_rotation(account.id, state.now_ms()).await {
                Ok(r) => r.is_some(),
                Err(e) => return db_failed(e),
            };
            pass(req, next, client, Some(account.id), blocked).await
        }
        // An account's id, switch off: the test flag doesn't open it.
        Some(_) => refuse(StatusCode::UNAUTHORIZED, "sign_in_required"),
        None if state.cfg.allow_any_client => {
            // A pending rotation id is its account's too.
            match state.db.rotation_by_pending(client).await {
                Ok(None) => pass(req, next, client, None, false).await,
                Ok(Some(_)) => refuse(StatusCode::UNAUTHORIZED, "sign_in_required"),
                Err(e) => db_failed(e),
            }
        }
        None => refuse(StatusCode::UNAUTHORIZED, "sign_in_required"),
    }
}

/// Logs each request (`debug`): method, redacted path, status.
pub(crate) async fn log_request(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = redact(req.uri().path());
    let resp = next.run(req).await;
    debug!(%method, %path, status = resp.status().as_u16(), "request");
    resp
}

/// `path` with the segment after every `s` segment replaced by `<token>`.
fn redact(path: &str) -> String {
    let mut out = Vec::new();
    let mut after_s = false;
    for seg in path.split('/') {
        if after_s {
            out.push("<token>");
            after_s = false;
        } else {
            after_s = seg == "s";
            out.push(seg);
        }
    }
    out.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_hides_the_token_segment() {
        assert_eq!(
            redact("/sync/s/abc-DEF_1/v1/client/snapshot"),
            "/sync/s/<token>/v1/client/snapshot"
        );
        assert_eq!(redact("/s/abc/v1/client/x"), "/s/<token>/v1/client/x");
        assert_eq!(redact("/s/abc"), "/s/<token>");
        assert_eq!(redact("/s/s/s/x"), "/s/<token>/s/<token>");
        assert_eq!(redact("/s//v1"), "/s/<token>/v1");
        assert_eq!(
            redact("/sync/v1/client/snapshot"),
            "/sync/v1/client/snapshot"
        );
        assert_eq!(redact("/ss/abc/"), "/ss/abc/");
    }
}
