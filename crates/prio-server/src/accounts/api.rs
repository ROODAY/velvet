//! The account API, `<prefix>/account/api/*`: JSON in and out, bodies at most
//! 16 KiB.
//!
//! Callers authenticate with `Authorization: Bearer <session token>`
//! ([`caller`]); a token session also needs the scope each call names.
//! Changing the password needs a device session and the current password.
//! Errors are `{"error": "<code>", "message": "<text>"}` ([`ApiError`]).
//!
//! Argon2 runs on blocking threads. Sign-in for an unknown address verifies
//! against a dummy hash of the same cost, so it takes as long as a wrong
//! password.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use ring::rand::{SecureRandom, SystemRandom};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tracing::error;
use uuid::Uuid;

use super::db::{Account, DbError, Session, SessionKind};
use super::scopes::Scopes;
use super::secret::{check_password_rules, hash_password, normalize_email, verify_password};
use crate::config::SignupMode;
use crate::gate::json_response;
use crate::{AppState, now_ms};

/// Most bytes in a request body.
pub const MAX_BODY: usize = 16 * 1024;

/// The key format of new accounts.
const KEY_FORMAT: u8 = 2;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The routes, relative to `<prefix>/account/api`.
pub(crate) fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/info", get(info))
        .route("/signup", post(signup))
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", delete(revoke))
        .route("/tokens", post(tokens))
        .route("/password", post(password))
        .route("/taskwarrior", post(taskwarrior))
        // Answers hold tokens and account details.
        .layer(middleware::map_response(crate::sync::api::no_store))
}

/// An error answer: `{"error": code, "message": ...}`, plus `scope` for
/// `missing_scope` and `Retry-After` for `rate_limited`.
#[derive(Debug)]
pub(crate) struct ApiError {
    status: StatusCode,
    code: &'static str,
    scope: Option<&'static str>,
    retry_after: Option<u64>,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, code: &'static str) -> ApiError {
        ApiError {
            status,
            code,
            scope: None,
            retry_after: None,
        }
    }

    fn internal() -> ApiError {
        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal")
    }
}

/// The message for each error code.
fn message(code: &str) -> &'static str {
    match code {
        "signed_out" => "Not signed in, or the session was revoked.",
        "missing_scope" => "This token lacks the scope this call needs.",
        "device_required" => "This needs a signed-in device, not a token.",
        "wrong_password" => "The password is wrong.",
        "wrong_credentials" => "The email address or password is wrong.",
        "account_disabled" => "This account is disabled.",
        "signup_closed" => "This server doesn't take signups.",
        "invite_invalid" => "The invite code is missing, used or expired.",
        "email_taken" => "An account already has this email address.",
        "email_invalid" => "That isn't an email address.",
        "password_too_short" => "The password is too short.",
        "password_too_long" => "The password is too long.",
        "unknown_scope" => "Unknown scope.",
        "scope_exceeds_caller" => "A token can't have scopes its creator lacks.",
        "expiry_exceeds_caller" => "A token can't outlive the token that creates it.",
        "expires_invalid" => "Expiry must be 30 or 90 days, or a future time.",
        "rate_limited" => "Too many tries. Wait and try again.",
        "not_found" => "Not found.",
        "body_too_large" => "The request body is too large.",
        "bad_request" => "The request body isn't valid JSON for this call.",
        _ => "The server failed.",
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut body = json!({ "error": self.code, "message": message(self.code) });
        if let Some(scope) = self.scope {
            body["scope"] = json!(scope);
        }
        let mut resp = json_response(self.status, body);
        if let Some(secs) = self.retry_after {
            resp.headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        resp
    }
}

impl From<DbError> for ApiError {
    fn from(e: DbError) -> ApiError {
        match e {
            DbError::EmailTaken => ApiError::new(StatusCode::CONFLICT, "email_taken"),
            DbError::EmailInvalid => ApiError::new(StatusCode::BAD_REQUEST, "email_invalid"),
            DbError::Other(e) => {
                error!(error = %e, "account API: database failed");
                ApiError::internal()
            }
        }
    }
}

type ApiResult = Result<Response, ApiError>;

/// The authenticated caller.
pub(crate) struct Caller {
    pub(crate) session: Session,
    pub(crate) account: Account,
}

impl Caller {
    /// `403 missing_scope` unless the session has `scope` (one scope).
    pub(crate) fn need(&self, scope: Scopes) -> Result<(), ApiError> {
        if self.session.scopes.contains(scope) {
            return Ok(());
        }
        Err(ApiError {
            scope: scope.names().first().copied(),
            ..ApiError::new(StatusCode::FORBIDDEN, "missing_scope")
        })
    }
}

/// The session named by `Authorization: Bearer <token>`: `401 signed_out`
/// if missing, unknown, revoked or expired; `403 account_disabled`.
pub(crate) async fn caller(state: &AppState, headers: &HeaderMap) -> Result<Caller, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|t| !t.is_empty());
    let Some(token) = token else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "signed_out"));
    };
    let now = now_ms();
    let Some((session, account)) = state.db.session_by_token(token, now).await? else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "signed_out"));
    };
    if account.disabled {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "account_disabled"));
    }
    state.db.touch_session(session.id, now).await?;
    Ok(Caller { session, account })
}

/// The body as `T`: `413` past [`MAX_BODY`], `400 bad_request` if it isn't
/// such JSON.
async fn read_json<T: DeserializeOwned>(body: Body) -> Result<T, ApiError> {
    let bytes = axum::body::to_bytes(body, MAX_BODY)
        .await
        .map_err(|_| ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "body_too_large"))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "bad_request"))
}

/// The client's IP for rate limits: the rightmost `X-Forwarded-For` entry
/// with `TRUST_FORWARDED`, else the socket peer.
fn client_ip(trust_forwarded: bool, headers: &HeaderMap, ext: &Extensions) -> String {
    if trust_forwarded {
        let forwarded = headers
            .get_all("x-forwarded-for")
            .iter()
            .next_back()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .map(str::trim)
            .filter(|ip| !ip.is_empty());
        if let Some(ip) = forwarded {
            return ip.to_string();
        }
    }
    ext.get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(addr)| addr.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Counts a try against `key`: `429 rate_limited` past `limit` per `window`.
fn limit(state: &AppState, key: &str, limit: u32, window: Duration) -> Result<(), ApiError> {
    if state.limiter.check(key, limit, window) {
        return Ok(());
    }
    Err(ApiError {
        retry_after: Some(window.as_secs()),
        ..ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
    })
}

/// Runs Argon2 (or anything CPU-heavy) off the async workers.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| {
        error!(error = %e, "account API: blocking task failed");
        ApiError::internal()
    })
}

async fn hash(state: &AppState, password: String) -> Result<String, ApiError> {
    let limits = state.cfg.limits.clone();
    blocking(move || hash_password(&password, &limits))
        .await?
        .map_err(|e| {
            error!(error = %e, "account API: hashing failed");
            ApiError::internal()
        })
}

async fn verify(password: String, phc: String) -> Result<bool, ApiError> {
    blocking(move || verify_password(&password, &phc)).await
}

/// `400` with the password rule `password` breaks.
fn password_rules(state: &AppState, password: &str) -> Result<(), ApiError> {
    let min = state.cfg.limits.password_min_length as usize;
    check_password_rules(password, min).map_err(|code| ApiError::new(StatusCode::BAD_REQUEST, code))
}

/// A random (version 4) client id, from `ring`.
fn new_client_id() -> Uuid {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("the system's random number generator failed");
    uuid::Builder::from_random_bytes(bytes).into_uuid()
}

fn json(status: StatusCode, body: serde_json::Value) -> ApiResult {
    Ok(json_response(status, body))
}

fn no_content() -> ApiResult {
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `{token, client_id, key_format}` for a new device session.
async fn device_session(
    state: &AppState,
    account: &Account,
    name: &str,
    status: StatusCode,
) -> ApiResult {
    let (_, token) = state
        .db
        .create_session(
            account.id,
            SessionKind::Device,
            name,
            Scopes::ALL,
            None,
            now_ms(),
        )
        .await?;
    json(
        status,
        json!({
            "token": token,
            "client_id": account.client_id,
            "key_format": account.key_format,
        }),
    )
}

// Handlers.

async fn info(State(state): State<Arc<AppState>>) -> ApiResult {
    json(
        StatusCode::OK,
        json!({
            "signup": state.cfg.signup.as_str(),
            "smtp": false,
            "version": env!("CARGO_PKG_VERSION"),
        }),
    )
}

#[derive(Deserialize)]
struct SignupBody {
    email: String,
    password: String,
    #[serde(default)]
    invite: Option<String>,
    device_name: String,
}

async fn signup(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let mode = state.cfg.signup;
    if mode == SignupMode::Closed {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "signup_closed"));
    }
    let (parts, body) = req.into_parts();
    let ip = client_ip(state.cfg.trust_forwarded, &parts.headers, &parts.extensions);
    let per_hour = state.cfg.limits.rate_signup_per_hour;
    limit(&state, &format!("signup:{ip}"), per_hour, HOUR)?;
    let body: SignupBody = read_json(body).await?;
    normalize_email(&body.email).map_err(|code| ApiError::new(StatusCode::BAD_REQUEST, code))?;
    password_rules(&state, &body.password)?;
    if mode == SignupMode::Invite {
        // Taken before the address is checked, so someone without a valid
        // invite can't probe which addresses have accounts.
        let code = body.invite.as_deref().unwrap_or("");
        let taken = !code.is_empty() && state.db.take_invite(code, now_ms()).await?.is_some();
        if !taken {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "invite_invalid"));
        }
    }
    let phc = hash(&state, body.password).await?;
    let account = state
        .db
        .create_account(&body.email, &phc, new_client_id(), KEY_FORMAT, now_ms())
        .await?;
    device_session(&state, &account, &body.device_name, StatusCode::CREATED).await
}

#[derive(Deserialize)]
struct LoginBody {
    email: String,
    password: String,
    device_name: String,
}

async fn login(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let (parts, body) = req.into_parts();
    let ip = client_ip(state.cfg.trust_forwarded, &parts.headers, &parts.extensions);
    let body: LoginBody = read_json(body).await?;
    let limits = &state.cfg.limits;
    let email = normalize_email(&body.email).unwrap_or_else(|_| body.email.trim().to_lowercase());
    limit(
        &state,
        &format!("login-ip:{ip}"),
        limits.rate_login_ip_per_min,
        MINUTE,
    )?;
    limit(
        &state,
        &format!("login:{ip}:{email}"),
        limits.rate_login_per_min,
        MINUTE,
    )?;
    let account = state.db.account_by_email(&body.email).await?;
    // No account: verify against the dummy all the same.
    let phc = account
        .as_ref()
        .map_or_else(|| state.dummy_hash.clone(), |a| a.password_hash.clone());
    let matched = verify(body.password, phc).await?;
    let Some(account) = account.filter(|_| matched) else {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "wrong_credentials"));
    };
    if account.disabled {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "account_disabled"));
    }
    device_session(&state, &account, &body.device_name, StatusCode::OK).await
}

async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    state.db.revoke_session(caller.session.id).await?;
    no_content()
}

async fn me(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    caller.need(Scopes::ACCOUNT_READ)?;
    let a = &caller.account;
    json(
        StatusCode::OK,
        json!({
            "email": a.email,
            "email_verified": a.email_verified,
            "client_id": a.client_id,
            "key_format": a.key_format,
            "allow_taskwarrior": a.allow_taskwarrior,
        }),
    )
}

async fn sessions(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    caller.need(Scopes::ACCOUNT_READ)?;
    let now = now_ms();
    let list: Vec<serde_json::Value> = state
        .db
        .sessions(caller.account.id)
        .await?
        .into_iter()
        .filter(|s| s.expires_ms.is_none_or(|at| at > now))
        .map(|s| {
            json!({
                "id": s.id,
                "kind": match s.kind {
                    SessionKind::Device => "device",
                    SessionKind::Token => "token",
                },
                "name": s.name,
                "scopes": s.scopes,
                "created_ms": s.created_ms,
                "last_used_ms": s.last_used_ms,
                "expires_ms": s.expires_ms,
                "current": s.id == caller.session.id,
            })
        })
        .collect();
    json(StatusCode::OK, json!(list))
}

/// `DELETE sessions/{id}`: the caller itself, or (with `devices:write`)
/// another of the account's sessions. Another account's id is a `404`, like
/// an unknown one.
async fn revoke(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    let not_found = || ApiError::new(StatusCode::NOT_FOUND, "not_found");
    let id: i64 = id.parse().map_err(|_| not_found())?;
    if id == caller.session.id {
        state.db.revoke_session(id).await?;
        return no_content();
    }
    caller.need(Scopes::DEVICES_WRITE)?;
    let revoked = state
        .db
        .revoke_listed(caller.account.id, &[id], caller.session.id)
        .await?;
    if revoked == 0 {
        return Err(not_found());
    }
    no_content()
}

#[derive(Deserialize)]
struct TokenBody {
    name: String,
    scopes: Vec<String>,
    #[serde(default)]
    expires_days: Option<i64>,
    #[serde(default)]
    expires_ms: Option<i64>,
}

async fn tokens(State(state): State<Arc<AppState>>, headers: HeaderMap, body: Body) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    caller.need(Scopes::TOKENS_WRITE)?;
    let body: TokenBody = read_json(body).await?;
    let scopes = Scopes::parse(&body.scopes)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "unknown_scope"))?;
    if !caller.session.scopes.contains(scopes) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "scope_exceeds_caller"));
    }
    let now = now_ms();
    let expires_ms = match (body.expires_days, body.expires_ms) {
        (None, None) => None,
        (Some(days @ (30 | 90)), None) => Some(now + days * DAY_MS),
        (None, Some(at)) if at > now => Some(at),
        _ => return Err(ApiError::new(StatusCode::BAD_REQUEST, "expires_invalid")),
    };
    // Nor may it outlive the caller: never-expiring, or past its end.
    if let Some(caller_end) = caller.session.expires_ms
        && expires_ms.is_none_or(|end| end > caller_end)
    {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "expiry_exceeds_caller",
        ));
    }
    let (session, token) = state
        .db
        .create_session(
            caller.account.id,
            SessionKind::Token,
            &body.name,
            scopes,
            expires_ms,
            now,
        )
        .await?;
    json(
        StatusCode::CREATED,
        json!({ "token": token, "id": session.id }),
    )
}

#[derive(Deserialize)]
struct PasswordBody {
    password: String,
    new_password: String,
    #[serde(default)]
    revoke: Vec<i64>,
}

/// Device + password: sets a new password and revokes the listed sessions
/// of this account, never the caller.
async fn password(State(state): State<Arc<AppState>>, req: Request) -> ApiResult {
    let (parts, body) = req.into_parts();
    let caller = caller(&state, &parts.headers).await?;
    if caller.session.kind != SessionKind::Device {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "device_required"));
    }
    let body: PasswordBody = read_json(body).await?;
    password_rules(&state, &body.new_password)?;
    // Guessing the current password here counts like signing in.
    let ip = client_ip(state.cfg.trust_forwarded, &parts.headers, &parts.extensions);
    let key = format!("login:{ip}:{}", caller.account.email);
    limit(&state, &key, state.cfg.limits.rate_login_per_min, MINUTE)?;
    if !verify(body.password, caller.account.password_hash.clone()).await? {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "wrong_password"));
    }
    let phc = hash(&state, body.new_password).await?;
    state.db.set_password(caller.account.id, &phc).await?;
    state
        .db
        .revoke_listed(caller.account.id, &body.revoke, caller.session.id)
        .await?;
    no_content()
}

#[derive(Deserialize)]
struct TaskwarriorBody {
    on: bool,
}

async fn taskwarrior(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult {
    let caller = caller(&state, &headers).await?;
    caller.need(Scopes::TASKWARRIOR)?;
    let body: TaskwarriorBody = read_json(body).await?;
    state
        .db
        .set_allow_taskwarrior(caller.account.id, body.on)
        .await?;
    json(StatusCode::OK, json!({ "allow_taskwarrior": body.on }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(ip: &str) -> Extensions {
        let mut ext = Extensions::new();
        ext.insert(ConnectInfo(SocketAddr::new(ip.parse().unwrap(), 4000)));
        ext
    }

    fn forwarded(values: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in values {
            h.append("x-forwarded-for", HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn client_ip_is_the_peer_unless_forwarding_is_trusted() {
        let h = forwarded(&["1.1.1.1, 2.2.2.2"]);
        assert_eq!(client_ip(false, &h, &peer("10.0.0.1")), "10.0.0.1");
        // The rightmost entry: the one the trusted proxy added.
        assert_eq!(client_ip(true, &h, &peer("10.0.0.1")), "2.2.2.2");
        let h = forwarded(&["1.1.1.1", "3.3.3.3 "]);
        assert_eq!(client_ip(true, &h, &peer("10.0.0.1")), "3.3.3.3");
        // Trusted but missing: the peer.
        assert_eq!(client_ip(true, &HeaderMap::new(), &peer("::1")), "::1");
        assert_eq!(
            client_ip(false, &HeaderMap::new(), &Extensions::new()),
            "unknown"
        );
    }

    #[test]
    fn errors_have_a_code_and_a_message() {
        let resp = ApiError {
            retry_after: Some(60),
            ..ApiError::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited")
        }
        .into_response();
        assert_eq!(resp.status(), 429);
        assert_eq!(resp.headers()[header::RETRY_AFTER], "60");
    }

    #[test]
    fn client_ids_are_random_v4() {
        let (a, b) = (new_client_id(), new_client_id());
        assert_ne!(a, b);
        assert_eq!(a.get_version_num(), 4);
    }
}
