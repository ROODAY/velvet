//! Sending "sync now" to registered devices: coalescing, retries and
//! dead-endpoint removal.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::StatusCode;
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::push_store::Store;
use crate::{Config, now_ms, short};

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
    /// Devices inside their coalescing window. `true` means another push
    /// arrived in the window and is sent when it ends.
    windows: Mutex<HashMap<(Uuid, Uuid), bool>>,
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

    /// Queues "sync now" for every device registered under `client`.
    /// Returns at once; the pushes go out in the background.
    ///
    /// `sender` is the uploading session, if known. Registrations are keyed
    /// by device, not session, so it can't be matched to one yet and every
    /// device is pushed.
    pub(crate) fn upload(&self, client: Uuid, sender: Option<i64>) {
        let this = self.clone();
        tokio::spawn(async move {
            let since = now_ms() - this.inner.ttl_ms;
            let regs = match this.inner.store.list(client, since).await {
                Ok(regs) => regs,
                Err(e) => {
                    warn!(client = %short(&client), error = %e, "listing registrations failed");
                    return;
                }
            };
            let targets: Vec<Uuid> = regs.into_iter().map(|r| r.device).collect();
            debug!(
                client = %short(&client),
                sender = %sender.map(|s| s.to_string()).unwrap_or_else(|| "unknown".into()),
                devices = targets.len(),
                "upload"
            );
            for device in targets {
                this.schedule(client, device);
            }
        });
    }

    /// Sends now if the device is outside its window, else marks the window
    /// so one merged push goes out when it ends.
    fn schedule(&self, client: Uuid, device: Uuid) {
        let mut windows = self.windows();
        match windows.get_mut(&(client, device)) {
            Some(pending) => *pending = true,
            None => {
                windows.insert((client, device), false);
                drop(windows);
                tokio::spawn(self.clone().run_window(client, device));
            }
        }
    }

    async fn run_window(self, client: Uuid, device: Uuid) {
        loop {
            tokio::spawn(self.clone().deliver(client, device));
            tokio::time::sleep(self.inner.coalesce).await;
            let mut windows = self.windows();
            match windows.get_mut(&(client, device)) {
                Some(pending) if *pending => *pending = false,
                _ => {
                    windows.remove(&(client, device));
                    return;
                }
            }
        }
    }

    fn windows(&self) -> std::sync::MutexGuard<'_, HashMap<(Uuid, Uuid), bool>> {
        self.inner.windows.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// One push to the device's current endpoint, with retries.
    async fn deliver(self, client: Uuid, device: Uuid) {
        let (c, d) = (short(&client), short(&device));
        let since = now_ms() - self.inner.ttl_ms;
        let endpoint = match self.inner.store.endpoint(client, device, since).await {
            Ok(Some(endpoint)) => endpoint,
            Ok(None) => return, // unregistered meanwhile
            Err(e) => {
                warn!(client = %c, device = %d, error = %e, "reading registration failed");
                return;
            }
        };
        for attempt in 1..=TRIES {
            let sent = self.inner.http.post(&endpoint).body(PUSH_BODY).send().await;
            match sent {
                Ok(resp) if resp.status().is_success() => {
                    debug!(client = %c, device = %d, attempt, "push sent");
                    return;
                }
                Ok(resp) if matches!(resp.status(), StatusCode::NOT_FOUND | StatusCode::GONE) => {
                    let status = resp.status().as_u16();
                    match self
                        .inner
                        .store
                        .remove_endpoint(client, device, endpoint)
                        .await
                    {
                        Ok(_) => {
                            info!(client = %c, device = %d, status, "endpoint gone; registration removed")
                        }
                        Err(e) => {
                            warn!(client = %c, device = %d, error = %e, "removing registration failed")
                        }
                    }
                    return;
                }
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    warn!(client = %c, device = %d, attempt, status, "push failed");
                }
                // `without_url`: the endpoint is a capability URL; never log it.
                Err(e) => {
                    warn!(client = %c, device = %d, attempt, error = %e.without_url(), "push failed")
                }
            }
            if attempt < TRIES {
                tokio::time::sleep(self.inner.retry_backoff * 2u32.pow(attempt - 1)).await;
            }
        }
        warn!(client = %c, device = %d, "push dropped after {TRIES} tries");
    }
}

pub(crate) fn ttl_ms(ttl: Duration) -> i64 {
    i64::try_from(ttl.as_millis()).unwrap_or(i64::MAX / 2)
}
