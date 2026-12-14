//! `POST`/`DELETE <prefix>/push/register`, for the session in
//! `Authorization: Bearer` (the session is the device; it needs `sync`).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tracing::{info, warn};

use crate::accounts::api::{Caller, caller};
use crate::accounts::scopes::Scopes;
use crate::push_store::Registration;
use crate::webpush::{PushKeys, WebPushError};
use crate::{AppState, now_ms};

/// Request bodies are capped at 4 KiB.
pub const MAX_REGISTER_BODY: usize = 4 * 1024;

/// The only transport so far. FCM would be another value.
const UNIFIEDPUSH: &str = "unifiedpush";

#[derive(Deserialize)]
struct Body {
    transport: Option<String>,
    endpoint: Option<String>,
    p256dh: Option<String>,
    auth: Option<String>,
}

pub(crate) async fn register(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let who = match session(&state, &parts.headers).await {
        Ok(who) => who,
        Err(resp) => return resp,
    };
    let bytes = match axum::body::to_bytes(body, MAX_REGISTER_BODY).await {
        Ok(bytes) => bytes,
        Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
    };
    let Ok(body) = serde_json::from_slice::<Body>(&bytes) else {
        return bad_request("body must be JSON");
    };
    if body.transport.as_deref() != Some(UNIFIEDPUSH) {
        return bad_request("transport must be \"unifiedpush\"");
    }
    let Some(endpoint) = body.endpoint else {
        return bad_request("endpoint is required");
    };
    if let Err(msg) = check_endpoint(
        &endpoint,
        state.cfg.allow_http_endpoints,
        state.cfg.endpoint_hosts.as_deref(),
    ) {
        return bad_request(msg);
    }
    let keys = match (body.p256dh.as_deref(), body.auth.as_deref()) {
        (Some(p256dh), Some(auth)) => PushKeys::parse(p256dh, auth),
        _ => Err(WebPushError::BadKey),
    };
    let Ok(keys) = keys else {
        return bad_request("p256dh and auth must be the push keys");
    };
    let reg = Registration {
        session_id: who.session.id,
        transport: UNIFIEDPUSH.to_string(),
        endpoint,
        p256dh: keys.p256dh.to_vec(),
        auth: keys.auth.to_vec(),
        updated_at: now_ms(),
    };
    let (account, session) = (who.account.id, who.session.id);
    match state
        .store
        .upsert(account, reg, state.cfg.max_devices)
        .await
    {
        Ok(dropped) => {
            info!(account, session, dropped, "registered");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => {
            warn!(error = %e, "saving registration failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Removes the session's registration. The body, if any, is ignored.
pub(crate) async fn unregister(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let who = match session(&state, req.headers()).await {
        Ok(who) => who,
        Err(resp) => return resp,
    };
    let (account, session) = (who.account.id, who.session.id);
    match state.store.remove(session).await {
        Ok(existed) => {
            info!(account, session, existed, "unregistered");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => {
            warn!(error = %e, "removing registration failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// The calling session, with `sync`; else the account API's refusal.
pub(crate) async fn session(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Result<Caller, Response> {
    let who = caller(state, headers)
        .await
        .map_err(IntoResponse::into_response)?;
    who.need(Scopes::SYNC)
        .map_err(IntoResponse::into_response)?;
    Ok(who)
}

fn check_endpoint(
    endpoint: &str,
    allow_http: bool,
    hosts: Option<&[String]>,
) -> Result<(), &'static str> {
    let url = reqwest::Url::parse(endpoint).map_err(|_| "endpoint must be a URL")?;
    let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
        return Err("endpoint must be a URL");
    };
    match url.scheme() {
        "https" => {}
        "http" if allow_http => {}
        _ => return Err("endpoint must be an https:// URL"),
    }
    match hosts {
        Some(hosts) if !host_allowed(host, hosts) => Err("endpoint host is not allowed"),
        _ => Ok(()),
    }
}

/// Exact, case-insensitive match; an entry `.example.com` matches any
/// subdomain of `example.com` (but not `example.com` itself).
fn host_allowed(host: &str, hosts: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    hosts.iter().any(|allowed| {
        if allowed.starts_with('.') {
            host.ends_with(allowed.as_str())
        } else {
            host == *allowed
        }
    })
}

fn bad_request(msg: &'static str) -> Response {
    (StatusCode::BAD_REQUEST, msg).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints() {
        let any = None;
        assert!(check_endpoint("https://push.example.com/up?x=1", false, any).is_ok());
        assert!(check_endpoint("http://push.example.com/up", false, any).is_err());
        assert!(check_endpoint("http://push.example.com/up", true, any).is_ok());
        assert!(check_endpoint("ftp://push.example.com/up", true, any).is_err());
        assert!(check_endpoint("not a url", true, any).is_err());
        assert!(check_endpoint("https://", true, any).is_err());
    }

    fn hosts(list: &[&str]) -> Vec<String> {
        list.iter().map(|h| h.to_string()).collect()
    }

    #[test]
    fn unset_allows_any_host() {
        assert!(check_endpoint("https://anything.example.net/up", false, None).is_ok());
        assert!(check_endpoint("https://100.64.0.1/up", false, None).is_ok());
    }

    #[test]
    fn listed_hosts_match_exactly_ignoring_case() {
        let h = hosts(&["ntfy.example.com", "100.64.0.1"]);
        let ok = |e: &str| check_endpoint(e, false, Some(&h)).is_ok();
        assert!(ok("https://ntfy.example.com/up"));
        assert!(ok("https://NTFY.Example.COM:8443/up"));
        assert!(ok("https://100.64.0.1/up"));
        assert!(!ok("https://other.example.com/up"));
        assert!(!ok("https://a.ntfy.example.com/up"));
        assert!(!ok("https://ntfy.example.com.evil.example/up"));
        assert!(!ok("https://xntfy.example.com/up"));
        // The scheme rule still applies.
        assert!(!ok("http://ntfy.example.com/up"));
    }

    #[test]
    fn a_leading_dot_allows_subdomains() {
        let h = hosts(&[".example.com"]);
        let ok = |e: &str| check_endpoint(e, false, Some(&h)).is_ok();
        assert!(ok("https://ntfy.example.com/up"));
        assert!(ok("https://a.b.Example.com/up"));
        assert!(!ok("https://example.com/up"));
        assert!(!ok("https://badexample.com/up"));
        assert!(!ok("https://example.com.evil.example/up"));
        let h = hosts(&["example.com", ".example.com"]);
        assert!(check_endpoint("https://example.com/up", false, Some(&h)).is_ok());
    }
}
