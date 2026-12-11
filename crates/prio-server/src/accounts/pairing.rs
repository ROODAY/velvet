//! Pairing grants: a signed-in device (or a token with the `pair` scope)
//! makes a single-use grant, and a new device redeems it for a device
//! session.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;

use super::api::{
    ApiError, ApiResult, MINUTE, caller, client_ip, device_session, json, limit, read_json,
};
use super::scopes::Scopes;
use super::secret::check_name;
use crate::{AppState, ms};

/// `POST pair` (scope `pair`): `201 {grant, expires_ms}`. The grant is
/// shown once.
pub(super) async fn create(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    caller.need(Scopes::PAIR)?;
    let now = state.now_ms();
    let expires_ms = now + ms(state.cfg.limits.pairing);
    let (grant, token) = state
        .db
        .create_pairing_grant(caller.account.id, caller.session.id, expires_ms, now)
        .await?;
    json(
        StatusCode::CREATED,
        json!({ "grant": token, "expires_ms": grant.expires_ms }),
    )
}

#[derive(Deserialize)]
struct RedeemBody {
    grant: String,
    device_name: String,
}

/// `POST pair/redeem {grant, device_name}` (no auth, rate-limited per IP):
/// a device session as login gives. `400 grant_invalid` if the grant is
/// used, expired or unknown.
pub(super) async fn redeem(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let (parts, body) = req.into_parts();
    let ip = client_ip(state.cfg.trust_forwarded, &parts.headers, &parts.extensions);
    limit(
        &state,
        &format!("pair:{ip}"),
        state.cfg.limits.rate_pair_per_min,
        MINUTE,
    )?;
    let body: RedeemBody = read_json(body).await?;
    let device_name = check_name(&body.device_name)?;
    let grant_invalid = || ApiError::new(StatusCode::BAD_REQUEST, "grant_invalid");
    let grant = state
        .db
        .take_pairing_grant(&body.grant, state.now_ms())
        .await?
        .ok_or_else(grant_invalid)?;
    let account = state
        .db
        .account_by_id(grant.account_id)
        .await?
        .ok_or_else(grant_invalid)?;
    if account.disabled {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "account_disabled"));
    }
    device_session(&state, &account, &device_name, StatusCode::OK).await
}
