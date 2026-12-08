//! The transparent proxy to the sync server.

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use tracing::warn;
use uuid::Uuid;

use crate::AppState;

/// The sync server's limit for history segments and snapshots (100 MiB,
/// `MAX_SIZE` in taskchampion-sync-server 0.7.1's `api/add_version.rs` and
/// `api/add_snapshot.rs`).
pub(crate) const MAX_BODY: u64 = 100 * 1024 * 1024;

/// The header the protocol uses for the client id.
pub(crate) const CLIENT_ID: &str = "x-client-id";

/// Forwards `req` to `<upstream>/<path>?<query>` and streams the answer
/// back. After a `200` from add-version, queues pushes for the client's
/// other devices.
pub(crate) async fn forward(
    state: &AppState,
    req: Request,
    path: &str,
    sender: Option<Uuid>,
) -> Response {
    let (parts, body) = req.into_parts();
    let mut target = join(&state.cfg.upstream, path);
    if let Some(q) = parts.uri.query() {
        target.push('?');
        target.push_str(q);
    }
    let is_upload = parts.method == Method::POST && path.starts_with("/v1/client/add-version/");
    let client = client_id(&parts.headers);

    let length = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if length.is_some_and(|n| n > MAX_BODY) {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    // No Content-Length and no Transfer-Encoding means no body (RFC 9112 §6.3).
    let has_body = length.is_some() || parts.headers.contains_key(header::TRANSFER_ENCODING);

    let mut request = state
        .upstream
        .request(parts.method, target)
        .headers(strip_hop_by_hop(parts.headers));
    if has_body {
        let mut seen: u64 = 0;
        let limited = body.into_data_stream().map(move |chunk| {
            let chunk = chunk.map_err(std::io::Error::other)?;
            seen += chunk.len() as u64;
            if seen > MAX_BODY {
                return Err(std::io::Error::other("request body over the limit"));
            }
            Ok(chunk)
        });
        request = request.body(reqwest::Body::wrap_stream(limited));
    }

    let resp = match request.send().await {
        Ok(resp) => resp,
        Err(e) => {
            warn!(error = %e.without_url(), "upstream request failed");
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };

    if is_upload
        && resp.status() == reqwest::StatusCode::OK
        && let Some(client) = client
    {
        state.pusher.upload(client, sender);
    }

    let mut out = Response::builder().status(resp.status().as_u16());
    if let Some(headers) = out.headers_mut() {
        *headers = strip_hop_by_hop(resp.headers().clone());
    }
    out.body(Body::from_stream(resp.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

/// `<upstream>` + `path`, keeping any path the upstream URL has.
fn join(upstream: &reqwest::Url, path: &str) -> String {
    let base = upstream.as_str().trim_end_matches('/');
    format!("{base}{path}")
}

pub(crate) fn client_id(headers: &HeaderMap) -> Option<Uuid> {
    headers
        .get(CLIENT_ID)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| Uuid::parse_str(v.trim()).ok())
}

/// Drops the hop-by-hop headers (RFC 9110 §7.6.1), including any the
/// `Connection` header names, and `Host`, which the client sets for the
/// upstream.
fn strip_hop_by_hop(mut headers: HeaderMap) -> HeaderMap {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|name| HeaderName::from_bytes(name.trim().as_bytes()).ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in [
        header::CONNECTION,
        header::HOST,
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
    ] {
        headers.remove(name);
    }
    headers.remove("keep-alive");
    headers.remove("proxy-connection");
    headers
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn joins_onto_the_upstream_path() {
        let u = |s: &str| reqwest::Url::parse(s).unwrap();
        assert_eq!(
            join(&u("http://prio-sync:8080"), "/v1/client/snapshot"),
            "http://prio-sync:8080/v1/client/snapshot"
        );
        assert_eq!(
            join(&u("http://prio-sync:8080/base/"), "/v1/client/snapshot"),
            "http://prio-sync:8080/base/v1/client/snapshot"
        );
    }

    #[test]
    fn strips_hop_by_hop_but_keeps_protocol_headers() {
        let mut h = HeaderMap::new();
        for (k, v) in [
            ("connection", "keep-alive, x-custom-hop"),
            ("keep-alive", "timeout=5"),
            ("x-custom-hop", "1"),
            ("host", "tasks.example.com"),
            ("transfer-encoding", "chunked"),
            ("x-client-id", "id"),
            ("x-version-id", "v"),
            ("x-parent-version-id", "p"),
            ("x-snapshot-request", "urgency=low"),
            (
                "content-type",
                "application/vnd.taskchampion.history-segment",
            ),
            ("content-length", "10"),
        ] {
            h.append(k, HeaderValue::from_static(v));
        }
        let h = strip_hop_by_hop(h);
        let mut names: Vec<&str> = h.keys().map(HeaderName::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "content-length",
                "content-type",
                "x-client-id",
                "x-parent-version-id",
                "x-snapshot-request",
                "x-version-id"
            ]
        );
    }
}
