//! prio-server: the TaskChampion sync protocol, run in-process on its own
//! SQLite storage, plus a content-free "sync now" push to an account's other
//! devices after each successful upload.
//!
//! Design: `docs/superpowers/specs/2026-12-10-accounts-design.md` and
//! `docs/superpowers/specs/2026-12-07-instant-sync-design.md`.
//!
//! Routes, under the configured prefix (`PREFIX`, default empty):
//! - `GET <prefix>/`: `Prio server v<version>`;
//! - `<prefix>/s/{token}/v1/client/*`: the sync protocol (`sync::api`) for a
//!   session;
//! - `<prefix>/v1/client/*`: the sync protocol without a session (Taskwarrior,
//!   per account), both behind the `gate`;
//! - `<prefix>/account/api/*`: the account API (`accounts::api`);
//! - `POST`/`DELETE <prefix>/push/register`: add or remove the calling
//!   session's push registration.
//!
//! `/healthz` is served at the root, outside the prefix.

pub mod accounts;
pub mod sync;

mod config;
mod gate;
mod push;
mod push_store;
mod ratelimit;
mod register;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::http::header;
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use taskchampion_sync_server_core::{Server, ServerConfig};
use tracing::{info, warn};
use uuid::Uuid;

use sync::storage::SyncStorage;

pub use config::{Config, DEFAULT_DATA_DIR, DEFAULT_LISTEN, Limits, SignupMode};
pub use push::PUSH_BODY;
pub use push_store::Registration;

/// File name of the database inside `DATA_DIR`.
pub const DB_FILE: &str = "prio-server.sqlite3";

/// A configured prio-server: its databases, the sync core and its pusher.
#[derive(Clone)]
pub struct PrioServer {
    state: Arc<AppState>,
}

pub(crate) struct AppState {
    pub(crate) cfg: Config,
    /// Accounts, sessions and the rest of `prio-server.sqlite3`.
    pub(crate) db: accounts::db::Db,
    pub(crate) store: push_store::Store,
    pub(crate) pusher: push::Pusher,
    /// The sync protocol, on `sync_storage`.
    pub(crate) sync: Server,
    /// The sync core's storage (the same one; it is shared via an `Arc`).
    #[allow(dead_code)] // purges and checks come with accounts
    pub(crate) sync_storage: SyncStorage,
    /// The account API's rate limits.
    pub(crate) limiter: ratelimit::RateLimiter,
    /// Verified against when signing in to an unknown address
    /// (`accounts::secret::dummy_hash`).
    pub(crate) dummy_hash: String,
}

impl PrioServer {
    /// Opens (or creates) the databases in `cfg.data_dir`.
    pub fn new(cfg: Config) -> Result<PrioServer, String> {
        std::fs::create_dir_all(&cfg.data_dir)
            .map_err(|e| format!("creating DATA_DIR failed: {e}"))?;
        let db = accounts::db::Db::open(&cfg.data_dir.join(DB_FILE))
            .map_err(|e| format!("opening the database failed: {e}"))?;
        let store = push_store::Store::new(&db);
        let sync_storage = SyncStorage::open(&cfg.data_dir)
            .map_err(|e| format!("opening the sync database failed: {e:#}"))?;
        let pusher = push::Pusher::new(store.clone(), &cfg)
            .map_err(|e| format!("building the HTTP client failed: {e}"))?;
        let dummy_hash = accounts::secret::dummy_hash(&cfg.limits);
        Ok(PrioServer {
            state: Arc::new(AppState {
                cfg,
                dummy_hash,
                limiter: ratelimit::RateLimiter::new(),
                db,
                store,
                pusher,
                sync: Server::new(ServerConfig::default(), sync_storage.clone()),
                sync_storage,
            }),
        })
    }

    /// The HTTP app.
    pub fn router(&self) -> Router {
        let prefix = self.state.cfg.prefix.as_str();
        // Both routes nest the same handlers behind their own gate check.
        let state = self.state.clone();
        let by_session = sync::api::router()
            .route_layer(middleware::from_fn_with_state(state.clone(), gate::session));
        let plain =
            sync::api::router().route_layer(middleware::from_fn_with_state(state, gate::plain));
        let sync = Router::new()
            .nest("/s/{token}", by_session)
            .merge(plain)
            .layer(middleware::map_response(sync::api::no_store));
        let under_prefix = Router::new()
            .route(
                "/push/register",
                post(register::register).delete(register::unregister),
            )
            .nest("/account/api", accounts::api::router())
            .merge(sync);
        let index = get(index).layer(middleware::map_response(sync::api::no_store));
        let app = if prefix.is_empty() {
            Router::new().route("/", index).merge(under_prefix)
        } else {
            Router::new()
                .route(prefix, index.clone())
                .route(&format!("{prefix}/"), index)
                .nest(prefix, under_prefix)
        };
        app.route("/healthz", get(healthz))
            .layer(middleware::from_fn(gate::log_request))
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

    /// The account's live registrations, oldest first (for tests and tooling).
    pub async fn registrations(&self, account_id: i64) -> Result<Vec<Registration>, String> {
        let since = now_ms() - push::ttl_ms(self.state.cfg.registration_ttl);
        self.state
            .store
            .list(account_id, since)
            .await
            .map_err(|e| e.to_string())
    }
}

async fn healthz() -> Response {
    ([(header::CONTENT_TYPE, "text/plain")], "ok").into_response()
}

async fn index() -> String {
    format!("Prio server v{}", env!("CARGO_PKG_VERSION"))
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

    #[test]
    fn short_hides_the_id() {
        let id = Uuid::parse_str(DEV).unwrap();
        let s = short(&id);
        assert_eq!(s.len(), 8);
        assert_eq!(s, short(&id));
        assert!(!DEV.contains(&s));
    }
}
