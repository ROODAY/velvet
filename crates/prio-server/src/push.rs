//! Sending "sync now" to an account's registered sessions (its devices):
//! coalescing, retries and dead-endpoint removal.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use reqwest::StatusCode;
use tracing::{debug, info, warn};

use crate::push_store::{Store, Target};
use crate::webpush::{PushKeys, VapidKey, encrypt};
use crate::{Config, now_ms};

/// The whole push: it says only "sync now".
pub const PUSH_BODY: &str = r#"{"t":"sync"}"#;

/// Tries per push before it's dropped.
const TRIES: u32 = 3;

/// How long a push service keeps an undelivered push (seconds).
const PUSH_TTL_SECS: u32 = 3600;

/// A VAPID JWT lives this long, and is renewed when under an hour is left.
const JWT_LIFETIME_SECS: i64 = 12 * 60 * 60;
const JWT_RENEW_SECS: i64 = 60 * 60;

/// Most origins whose JWT is kept (registrations may name any host when
/// `ENDPOINT_HOSTS` is not set).
const JWT_CACHE_MAX: usize = 1000;

/// Drops the JWTs that have expired, and everything when the cache is still
/// at its limit.
fn prune_jwts(jwts: &mut HashMap<String, (String, i64)>, now: i64) {
    jwts.retain(|_, (_, exp)| *exp > now);
    if jwts.len() >= JWT_CACHE_MAX {
        jwts.clear();
    }
}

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
    vapid: Arc<VapidKey>,
    /// The JWT `sub`: the web app's address, when set.
    sub: Option<String>,
    /// VAPID JWTs by push service origin, with their expiry (unix seconds).
    jwts: Mutex<HashMap<String, (String, i64)>>,
    /// Sessions inside their coalescing window. `Some` holds the latest
    /// target of a push that arrived in the window; it is sent as it is when
    /// the window ends (a revoke deletes the registration meanwhile).
    windows: Mutex<HashMap<i64, Option<Target>>>,
}

impl Pusher {
    pub(crate) fn new(store: Store, cfg: &Config, vapid: Arc<VapidKey>) -> reqwest::Result<Pusher> {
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
                vapid,
                sub: Some(cfg.web_url.clone()).filter(|u| !u.is_empty()),
                jwts: Mutex::new(HashMap::new()),
                windows: Mutex::new(HashMap::new()),
            }),
        })
    }

    /// Queues "sync now" for every session registered under the account
    /// but `sender`, the uploading session. Returns at once; the pushes go
    /// out in the background.
    pub(crate) fn upload(&self, account_id: i64, sender: i64) {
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
            let targets: Vec<Target> = regs
                .into_iter()
                .filter(|r| r.session_id != sender)
                .map(Target::from)
                .collect();
            debug!(
                account = account_id,
                sender,
                devices = targets.len(),
                "upload"
            );
            for target in targets {
                this.send(target);
            }
        });
    }

    /// Sends "sync now" to `target` now if its session is outside its
    /// window, else keeps it (the latest wins) so one merged push goes out
    /// when the window ends.
    pub(crate) fn send(&self, target: Target) {
        let session = target.session_id;
        let mut windows = self.windows();
        match windows.get_mut(&session) {
            Some(pending) => *pending = Some(target),
            None => {
                windows.insert(session, None);
                drop(windows);
                tokio::spawn(self.clone().run_window(target));
            }
        }
    }

    async fn run_window(self, target: Target) {
        let session = target.session_id;
        let mut target = target;
        loop {
            tokio::spawn(self.clone().deliver(session, target));
            tokio::time::sleep(self.inner.coalesce).await;
            let mut windows = self.windows();
            match windows.get_mut(&session).and_then(Option::take) {
                Some(next) => target = next,
                None => {
                    windows.remove(&session);
                    return;
                }
            }
        }
    }

    fn windows(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Option<Target>>> {
        self.inner.windows.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The JWT for the push service at `origin`, made or renewed as needed.
    fn jwt(&self, origin: &str) -> String {
        let now = now_ms() / 1000;
        let mut jwts = self.inner.jwts.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((jwt, exp)) = jwts.get(origin)
            && *exp - now >= JWT_RENEW_SECS
        {
            return jwt.clone();
        }
        prune_jwts(&mut jwts, now);
        let exp = now + JWT_LIFETIME_SECS;
        let jwt = self.inner.vapid.jwt(origin, exp, self.inner.sub.as_deref());
        jwts.insert(origin.to_string(), (jwt.clone(), exp));
        jwt
    }

    /// One push, with retries: to the session's registration as it is now
    /// (a device may have registered again meanwhile), else to `target` (a
    /// revoke deletes the registration but its notice must still go out).
    async fn deliver(self, session: i64, target: Target) {
        let since = now_ms() - self.inner.ttl_ms;
        let target = match self.inner.store.target(session, since).await {
            Ok(Some(fresh)) => fresh,
            Ok(None) => target,
            Err(e) => {
                warn!(session, error = %e, "reading registration failed");
                target
            }
        };
        let endpoint = target.endpoint;
        let body = match PushKeys::from_bytes(&target.p256dh, &target.auth)
            .and_then(|keys| encrypt(&keys, PUSH_BODY.as_bytes()))
        {
            Ok(body) => body,
            Err(e) => {
                warn!(session, error = %e, "push dropped");
                return;
            }
        };
        let Ok(url) = reqwest::Url::parse(&endpoint) else {
            warn!(session, "push dropped: the endpoint is not a URL");
            return;
        };
        let authorization = format!(
            "vapid t={}, k={}",
            self.jwt(&url.origin().ascii_serialization()),
            self.inner.vapid.public_key_b64()
        );
        for attempt in 1..=TRIES {
            let sent = self
                .inner
                .http
                .post(&endpoint)
                .header("Content-Encoding", "aes128gcm")
                .header("Content-Type", "application/octet-stream")
                .header("TTL", PUSH_TTL_SECS)
                .header("Urgency", "high")
                .header("Authorization", &authorization)
                .body(body.clone())
                .send()
                .await;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(exp: i64) -> (String, i64) {
        ("jwt".to_string(), exp)
    }

    #[test]
    fn expired_jwts_are_dropped() {
        let mut jwts = HashMap::from([
            ("https://old.example".to_string(), entry(99)),
            ("https://now.example".to_string(), entry(100)),
            ("https://live.example".to_string(), entry(101)),
        ]);
        prune_jwts(&mut jwts, 100);
        assert_eq!(jwts.len(), 1);
        assert!(jwts.contains_key("https://live.example"));
    }

    #[test]
    fn the_jwt_cache_is_capped() {
        let mut jwts: HashMap<_, _> = (0..JWT_CACHE_MAX)
            .map(|i| (format!("https://h{i}.example"), entry(1_000)))
            .collect();
        prune_jwts(&mut jwts, 10);
        assert!(jwts.is_empty(), "a full cache starts over");
        jwts.insert("https://a.example".to_string(), entry(1_000));
        prune_jwts(&mut jwts, 10);
        assert_eq!(jwts.len(), 1, "a cache under the cap keeps live entries");
    }
}
