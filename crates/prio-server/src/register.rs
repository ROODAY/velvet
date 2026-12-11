//! `POST`/`DELETE <prefix>/push/register`.

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tracing::{info, warn};
use uuid::Uuid;

use crate::proxy::{CLIENT_ID, client_id};
use crate::store::Registration;
use crate::{AppState, now_ms, short};

/// Request bodies are capped at 4 KiB.
pub const MAX_REGISTER_BODY: usize = 4 * 1024;

/// The only transport so far. FCM would be another value.
const UNIFIEDPUSH: &str = "unifiedpush";

#[derive(Deserialize)]
struct Body {
    device: Uuid,
    transport: Option<String>,
    endpoint: Option<String>,
}

pub(crate) async fn register(state: &AppState, req: Request) -> Response {
    let (client, body) = match read(state, req).await {
        Ok(read) => read,
        Err(resp) => return resp,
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
    let reg = Registration {
        device: body.device,
        transport: UNIFIEDPUSH.to_string(),
        endpoint,
        updated_at: now_ms(),
    };
    match state.store.upsert(client, reg, state.cfg.max_devices).await {
        Ok(dropped) => {
            info!(client = %short(&client), device = %short(&body.device), dropped, "registered");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => {
            warn!(error = %e, "saving registration failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub(crate) async fn unregister(state: &AppState, req: Request) -> Response {
    let (client, body) = match read(state, req).await {
        Ok(read) => read,
        Err(resp) => return resp,
    };
    match state.store.remove(client, body.device).await {
        Ok(existed) => {
            info!(client = %short(&client), device = %short(&body.device), existed, "unregistered");
            StatusCode::NO_CONTENT.into_response()
        }
        Err(e) => {
            warn!(error = %e, "removing registration failed");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Reads the client id and the body, then checks the client id with the
/// sync server.
async fn read(state: &AppState, req: Request) -> Result<(Uuid, Body), Response> {
    let Some(client) = client_id(req.headers()) else {
        return Err(bad_request("X-Client-Id must be a UUID"));
    };
    let bytes = axum::body::to_bytes(req.into_body(), MAX_REGISTER_BODY)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE.into_response())?;
    let body: Body = serde_json::from_slice(&bytes)
        .map_err(|_| bad_request("body must be JSON with a device UUID"))?;
    check_client(state, client).await?;
    Ok((client, body))
}

/// Asks the sync server about the client. Its `403` means the client isn't on
/// its `--allow-client-id` list. A `404` (no versions yet, or an unknown
/// client under `--no-create-clients`) is accepted.
async fn check_client(state: &AppState, client: Uuid) -> Result<(), Response> {
    let url = format!(
        "{}/v1/client/get-child-version/{}",
        state.cfg.upstream.as_str().trim_end_matches('/'),
        Uuid::nil()
    );
    let resp = state
        .upstream
        .get(url)
        .header(CLIENT_ID, client.to_string())
        .send()
        .await
        .map_err(|e| {
            warn!(error = %e.without_url(), "client check failed");
            StatusCode::BAD_GATEWAY.into_response()
        })?;
    match resp.status().as_u16() {
        200..=299 | 404 | 410 => Ok(()),
        403 => {
            info!(client = %short(&client), "registration refused: client not allowed");
            Err(StatusCode::FORBIDDEN.into_response())
        }
        status => {
            warn!(
                status,
                "client check: unexpected status from the sync server"
            );
            Err(StatusCode::BAD_GATEWAY.into_response())
        }
    }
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
