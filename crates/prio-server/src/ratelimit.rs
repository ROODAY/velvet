//! In-memory rate limits: a fixed window per key. Keys name what they limit
//! (`login:<ip>:<email>`), so each key always has one limit and one window.
//! Windows that have ended are pruned every 10 minutes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often ended windows are dropped.
const PRUNE_EVERY: Duration = Duration::from_secs(10 * 60);

pub(crate) struct RateLimiter {
    inner: Mutex<Inner>,
}

struct Inner {
    windows: HashMap<String, Window>,
    pruned: Instant,
}

struct Window {
    start: Instant,
    len: Duration,
    count: u32,
}

impl Window {
    fn ended(&self, now: Instant) -> bool {
        now.duration_since(self.start) >= self.len
    }
}

impl RateLimiter {
    pub(crate) fn new() -> RateLimiter {
        RateLimiter {
            inner: Mutex::new(Inner {
                windows: HashMap::new(),
                pruned: Instant::now(),
            }),
        }
    }

    /// Counts one try for `key`: `false` once `limit` tries were already
    /// counted in its current `window`.
    pub(crate) fn check(&self, key: &str, limit: u32, window: Duration) -> bool {
        self.check_at(key, limit, window, Instant::now())
    }

    fn check_at(&self, key: &str, limit: u32, window: Duration, now: Instant) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if now.duration_since(inner.pruned) >= PRUNE_EVERY {
            inner.windows.retain(|_, w| !w.ended(now));
            inner.pruned = now;
        }
        let fresh = Window {
            start: now,
            len: window,
            count: 0,
        };
        let w = inner.windows.entry(key.to_string()).or_insert(fresh);
        if w.ended(now) {
            *w = Window {
                start: now,
                len: window,
                count: 0,
            };
        }
        if w.count >= limit {
            return false;
        }
        w.count += 1;
        true
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner.lock().unwrap().windows.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn limit_then_refuse_until_the_window_ends() {
        let r = RateLimiter::new();
        let t = Instant::now();
        for _ in 0..3 {
            assert!(r.check_at("k", 3, MIN, t));
        }
        assert!(!r.check_at("k", 3, MIN, t + Duration::from_secs(59)));
        // Keys are separate.
        assert!(r.check_at("other", 3, MIN, t));
        // A new window.
        assert!(r.check_at("k", 3, MIN, t + MIN));
        assert!(r.check_at("k", 3, MIN, t + MIN));
    }

    #[test]
    fn ended_windows_are_pruned() {
        let r = RateLimiter::new();
        let t = Instant::now();
        assert!(r.check_at("short", 1, MIN, t));
        assert!(r.check_at("long", 1, 60 * MIN, t));
        assert_eq!(r.len(), 2);
        // Ten minutes on: the minute window is gone, the hour stays.
        assert!(r.check_at("x", 1, MIN, t + PRUNE_EVERY));
        assert_eq!(r.len(), 2);
        assert!(!r.check_at("long", 1, 60 * MIN, t + PRUNE_EVERY));
    }
}
