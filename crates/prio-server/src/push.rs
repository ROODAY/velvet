//! Sending "sync now" to an account's registered sessions (its devices):
//! coalescing, retries and dead-endpoint removal.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::StatusCode;
use tracing::{debug, info, warn};

use crate::push_store::Store;
use crate::{Config, now_ms};

/// The whole push: it says only "sync now".
pub const PUSH_BODY: &str = r#"{"t":"sync"}"#;

/// Tries per push before it's dropped.
const TRIES: u32 = 3;

#[derive(Clone)]
pub(crate) struct Pusher {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    http: reqwest::Client,
    coalesce: Duration,
    retry_backoff: Duration,
    ttl_ms: i64,
    /// Sessions inside their coalescing window. `true` means another push
    /// arrived in the window and is sent when it ends.
    windows: Mutex<HashMap<i64, bool>>,
}

impl Pusher {
    pub(crate) fn new(store: Store, cfg: &Config) -> reqwest::Result<Pusher> {
        let http = reqwest::Client::builder()
            .timeout(cfg.push_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Pusher {
            inner: Arc::new(Inner {
                store,
                http,
                coalesce: cfg.coalesce,
                retry_backoff: cfg.retry_backoff,
                ttl_ms: ttl_ms(cfg.registration_ttl),
                windows: Mutex::new(HashMap::new()),
            }),
        })
    }

    /// Queues "sync now" for every session registered under the account
    /// but `sender`, the uploading session (`None`: the plain route, every
    /// session is pushed). Returns at once; the pushes go out in the
    /// background.
    pub(crate) fn upload(&self, account_id: i64, sender: Option<i64>) {
        let this = self.clone();
        tokio::spawn(async move {
            let since = now_ms() - this.inner.ttl_ms;
            let regs = match this.inner.store.list(account_id, since).await {
                Ok(regs) => regs,
                Err(e) => {
                    warn!(account = account_id, error = %e, "listing registrations failed");
                    return;
                }
            };
            let targets: Vec<i64> = regs
                .into_iter()
                .map(|r| r.session_id)
                .filter(|&s| Some(s) != sender)
                .collect();
            debug!(
                account = account_id,
                sender = %sender.map(|s| s.to_string()).unwrap_or_else(|| "none".into()),
                devices = targets.len(),
                "upload"
            );
            for session in targets {
                this.schedule(session);
            }
        });
    }

    /// Sends now if the session is outside its window, else marks the
    /// window so one merged push goes out when it ends.
    fn schedule(&self, session: i64) {
        let mut windows = self.windows();
        match windows.get_mut(&session) {
            Some(pending) => *pending = true,
            None => {
                windows.insert(session, false);
                drop(windows);
                tokio::spawn(self.clone().run_window(session));
            }
        }
    }

    async fn run_window(self, session: i64) {
        loop {
            tokio::spawn(self.clone().deliver(session));
            tokio::time::sleep(self.inner.coalesce).await;
            let mut windows = self.windows();
            match windows.get_mut(&session) {
                Some(pending) if *pending => *pending = false,
                _ => {
                    windows.remove(&session);
                    return;
                }
            }
        }
    }

    fn windows(&self) -> std::sync::MutexGuard<'_, HashMap<i64, bool>> {
        self.inner.windows.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// One push to the session's current endpoint, with retries.
    async fn deliver(self, session: i64) {
        let since = now_ms() - self.inner.ttl_ms;
        let endpoint = match self.inner.store.endpoint(session, since).await {
            Ok(Some(endpoint)) => endpoint,
            Ok(None) => return, // unregistered meanwhile
            Err(e) => {
                warn!(session, error = %e, "reading registration failed");
                return;
            }
        };
        for attempt in 1..=TRIES {
            let sent = self.inner.http.post(&endpoint).body(PUSH_BODY).send().await;
            match sent {
                Ok(resp) if resp.status().is_success() => {
                    debug!(session, attempt, "push sent");
                    return;
                }
                Ok(resp) if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::GONE) => {
                    let status = resp.status().as_u16();
                    match self.inner.store.remove_endpoint(session, endpoint).await {
                        Ok(_) => {
                            info!(session, status, "endpoint gone; registration removed")
                        }
                        Err(e) => {
                            warn!(session, error = %e, "removing registration failed")
                        }
                    }
                    return;
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    warn!(session, attempt, status, "push failed");
                }
                // `without_url`: the endpoint is a capability URL; never log it.
                Err(e) => {
                    warn!(session, attempt, error = %e.without_url(), "push failed")
                }
            }
            if attempt < TRIES {
                tokio::time::sleep(self.inner.retry_backoff * 2u32.pow(attempt - 1)).await;
            }
        }
        warn!(session, "push dropped after {TRIES} tries");
    }
}

pub(crate) fn ttl_ms(ttl: Duration) -> i64 {
    i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX / 2)
}
