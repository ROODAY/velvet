//! prio-server: a pass-through proxy in front of `taskchampion-sync-server`
//! that sends a content-free "sync now" push to an account's other devices
//! after each successful upload.
//!
//! Design: `docs/superpowers/specs/2026-12-07-instant-sync-design.md`.
//!
//! Routes, under the configured prefix (`PREFIX`, default empty):
//! - `POST`/`DELETE <prefix>/push/register`: add or remove a registration;
//! - `<prefix>/d/<device>/<rest>`: forwarded to `<UPSTREAM>/<rest>`, and the
//!   device is the sender of any upload;
//! - `<prefix>/<rest>`: forwarded to `<UPSTREAM>/<rest>` (sender unknown).
//!
//! `/healthz` is served at the root, outside the prefix.

pub mod sync;

mod config;
mod proxy;
mod push;
mod register;
mod store;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use tracing::{info, warn};
use uuid::Uuid;

pub use config::{Config, DEFAULT_DATA_DIR, DEFAULT_LISTEN};
pub use push::PUSH_BODY;
pub use store::Registration;

/// File name of the database inside `DATA_DIR`.
pub const DB_FILE: &str = "prio-server.sqlite3";

/// A configured prio-server: its database, its HTTP clients and its pusher.
#[derive(Clone)]
pub struct PrioServer {
    state: Arc<AppState>,
}

pub(crate) struct AppState {
    pub(crate) cfg: Config,
    pub(crate) store: store::Store,
    /// Client for the sync server: no redirects, no overall timeout (uploads
    /// can be large).
    pub(crate) upstream: reqwest::Client,
    pub(crate) pusher: push::Pusher,
}

impl PrioServer {
    /// Opens (or creates) the database in `cfg.data_dir`.
    pub fn new(cfg: Config) -> Result<PrioServer, String> {
        std::fs::create_dir_all(&cfg.data_dir)
            .map_err(|e| format!("creating DATA_DIR failed: {e}"))?;
        let store = store::Store::open(&cfg.data_dir.join(DB_FILE))
            .map_err(|e| format!("opening the database failed: {e}"))?;
        let upstream = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("building the HTTP client failed: {e}"))?;
        let pusher = push::Pusher::new(store.clone(), &cfg)
            .map_err(|e| format!("building the HTTP client failed: {e}"))?;
        Ok(PrioServer {
            state: Arc::new(AppState {
                cfg,
                store,
                upstream,
                pusher,
            }),
        })
    }

    /// The HTTP app.
    pub fn router(&self) -> Router {
        Router::new()
            .route("/healthz", get(healthz))
            .fallback(dispatch)
            .with_state(self.state.clone())
    }

    /// Deletes expired registrations now and then every hour, in the background.
    pub fn spawn_sweeper(&self) {
        let state = self.state.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_secs(60 * 60));
            loop {
                every.tick().await;
                let before = now_ms() - push::ttl_ms(state.cfg.registration_ttl);
                match state.store.expire(before).await {
                    Ok(0) => {}
                    Ok(n) => info!(removed = n, "expired registrations removed"),
                    Err(e) => warn!(error = %e, "expiring registrations failed"),
                }
            }
        });
    }

    /// The client's live registrations, oldest first (for tests and tooling).
    pub async fn registrations(&self, client: Uuid) -> Result<Vec<Registration>, String> {
        let since = now_ms() - push::ttl_ms(self.state.cfg.registration_ttl);
        self.state
            .store
            .list(client, since)
            .await
            .map_err(|e| e.to_string())
    }
}

async fn healthz() -> Response {
    ([(header::CONTENT_TYPE, "text/plain")], "ok").into_response()
}

/// Where a request under the prefix goes.
#[derive(Debug, PartialEq, Eq)]
enum Route<'a> {
    Register,
    /// Forward `path` (starts with `/`) upstream; `device` is the sender.
    Forward {
        device: Option<Uuid>,
        path: &'a str,
    },
}

/// Splits a request path. `None` means it isn't under the prefix.
fn route<'a>(prefix: &str, path: &'a str) -> Option<Route<'a>> {
    let rest = path.strip_prefix(prefix)?;
    let rest = match rest {
        "" => "/",
        r if r.starts_with('/') => r,
        _ => return None, // "/syncfoo" under prefix "/sync"
    };
    if rest == "/push/register" {
        return Some(Route::Register);
    }
    if let Some(after) = rest.strip_prefix("/d/") {
        let (id, tail) = match after.find('/') {
            Some(i) => (&after[..i], &after[i..]),
            None => (after, "/"),
        };
        if let Ok(device) = Uuid::parse_str(id) {
            return Some(Route::Forward {
                device: Some(device),
                path: tail,
            });
        }
    }
    Some(Route::Forward {
        device: None,
        path: rest,
    })
}

async fn dispatch(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    match route(&state.cfg.prefix, &path) {
        None => StatusCode::NOT_FOUND.into_response(),
        Some(Route::Register) => match *req.method() {
            Method::POST => register::register(&state, req).await,
            Method::DELETE => register::unregister(&state, req).await,
            _ => (
                StatusCode::METHOD_NOT_ALLOWED,
                [(header::ALLOW, "POST, DELETE")],
            )
                .into_response(),
        },
        Some(Route::Forward { device, path }) => proxy::forward(&state, req, path, device).await,
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// The log filter: prio-server's own events at `level`; other crates' (hyper,
/// reqwest) at warn and above only, since their debug output names the hosts
/// and ports they connect to, push endpoints included.
pub fn log_filter(level: tracing::Level) -> tracing_subscriber::filter::Targets {
    use tracing_subscriber::filter::LevelFilter;
    let ours = LevelFilter::from_level(level);
    tracing_subscriber::filter::Targets::new()
        .with_default(ours.min(LevelFilter::WARN))
        .with_target("prio_server", ours)
}

/// A short, stable tag for an id in logs, so the id itself is never logged.
pub fn short(id: &Uuid) -> String {
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "6f1c3c1e-4b7a-4b8e-9d0a-1c2b3d4e5f60";

    fn fwd<'a>(device: Option<&str>, path: &'a str) -> Option<Route<'a>> {
        Some(Route::Forward {
            device: device.map(|d| Uuid::parse_str(d).unwrap()),
            path,
        })
    }

    #[test]
    fn routes_without_prefix() {
        assert_eq!(route("", "/push/register"), Some(Route::Register));
        assert_eq!(
            route("", "/v1/client/snapshot"),
            fwd(None, "/v1/client/snapshot")
        );
        let p = format!("/d/{DEV}/v1/client/add-version/x");
        assert_eq!(route("", &p), fwd(Some(DEV), "/v1/client/add-version/x"));
        let p = format!("/d/{DEV}");
        assert_eq!(route("", &p), fwd(Some(DEV), "/"));
        // Not a UUID: forwarded as is.
        assert_eq!(route("", "/d/nope/v1"), fwd(None, "/d/nope/v1"));
        assert_eq!(route("", "/"), fwd(None, "/"));
    }

    #[test]
    fn routes_with_prefix() {
        assert_eq!(route("/sync", "/sync/push/register"), Some(Route::Register));
        let p = format!("/sync/d/{DEV}/v1/client/snapshot");
        assert_eq!(route("/sync", &p), fwd(Some(DEV), "/v1/client/snapshot"));
        assert_eq!(route("/sync", "/sync"), fwd(None, "/"));
        assert_eq!(route("/sync", "/v1/client/snapshot"), None);
        assert_eq!(route("/sync", "/syncx/v1"), None);
        // The register route is only at the prefix's root.
        let p = format!("/sync/d/{DEV}/push/register");
        assert_eq!(route("/sync", &p), fwd(Some(DEV), "/push/register"));
    }

    #[test]
    fn short_hides_the_id() {
        let id = Uuid::parse_str(DEV).unwrap();
        let s = short(&id);
        assert_eq!(s.len(), 8);
        assert_eq!(s, short(&id));
        assert!(!DEV.contains(&s));
    }
}
