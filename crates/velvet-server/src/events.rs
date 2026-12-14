//! `GET <prefix>/push/events`: a server-sent events stream for an open web
//! app. It says `sync` whenever another session of the account uploads, so
//! the app syncs at once without a push service.
//!
//! Frames: `event: sync\ndata:\n\n`, and a comment `: k\n\n` every
//! `Limits::keepalive` (and first, so proxies flush the headers).
//!
//! Each stream is a task that owns the response channel; the hub only keeps
//! the sending end of the task's inbox. Dropping that end (the hub closing a
//! stream) ends the task, which ends the response.

use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body::Frame;
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::{info, warn};

use crate::config::Limits;
use crate::{AppState, register};

const SYNC: &[u8] = b"event: sync\ndata:\n\n";
const KEEPALIVE: &[u8] = b": k\n\n";

/// Connects per session per minute.
const CONNECTS_PER_MIN: u32 = 20;

/// Frames queued for a stream's task, and chunks queued for its response.
const QUEUE: usize = 16;

/// What the hub tells a stream's task.
enum Msg {
    /// Another session uploaded.
    Sync,
    /// Say `sync` now, then end (a session's sign-out).
    Final,
}

struct Entry {
    session: i64,
    id: u64,
    tx: mpsc::Sender<Msg>,
}

/// The server has no room for another stream.
pub(crate) struct Busy;

/// The open event streams, by account.
#[derive(Clone)]
pub(crate) struct Hub {
    inner: Arc<HubInner>,
}

struct HubInner {
    per_session: usize,
    per_account: usize,
    total: usize,
    next_id: AtomicU64,
    closed: AtomicBool,
    /// Streams of an account, oldest first.
    streams: Mutex<HashMap<i64, Vec<Entry>>>,
}

/// A stream the hub knows: the receiving ends of its inbox.
pub(crate) struct EventStream {
    id: u64,
    rx: mpsc::Receiver<Msg>,
}

impl Hub {
    pub(crate) fn new(limits: &Limits) -> Hub {
        Hub {
            inner: Arc::new(HubInner {
                per_session: limits.event_streams_per_session as usize,
                per_account: limits.event_streams_per_account as usize,
                total: limits.event_streams as usize,
                next_id: AtomicU64::new(0),
                closed: AtomicBool::new(false),
                streams: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Whether the channel is off (a cap of `0`).
    fn off(&self) -> bool {
        let h = &self.inner;
        h.per_session == 0 || h.per_account == 0 || h.total == 0
    }

    fn streams(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Vec<Entry>>> {
        self.inner.streams.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Registers a stream. Past the per-session or per-account cap the
    /// oldest stream is closed to make room; past the server-wide cap, or
    /// once shutting down, it is `Busy`.
    pub(crate) fn open(&self, account: i64, session: i64) -> Result<EventStream, Busy> {
        let h = &self.inner;
        let mut map = self.streams();
        if h.closed.load(Ordering::SeqCst) {
            return Err(Busy);
        }
        let mine = map.get(&account).map_or(&[][..], Vec::as_slice);
        let mut evict: Vec<u64> = Vec::new();
        if mine.iter().filter(|e| e.session == session).count() >= h.per_session {
            evict.extend(mine.iter().find(|e| e.session == session).map(|e| e.id));
        }
        if mine.len() - evict.len() >= h.per_account {
            evict.extend(mine.iter().map(|e| e.id).find(|id| !evict.contains(id)));
        }
        let all: usize = map.values().map(Vec::len).sum();
        if all - evict.len() >= h.total {
            return Err(Busy);
        }
        let mine = map.entry(account).or_default();
        mine.retain(|e| !evict.contains(&e.id));
        let id = h.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel(QUEUE);
        mine.push(Entry { session, id, tx });
        Ok(EventStream { id, rx })
    }

    /// Tells every stream of `account` except `sender`'s to say `sync`.
    /// A full inbox already holds one.
    pub(crate) fn upload(&self, account: i64, sender: i64) {
        let mut map = self.streams();
        let Some(mine) = map.get_mut(&account) else {
            return;
        };
        mine.retain(|e| {
            e.session == sender
                || !matches!(
                    e.tx.try_send(Msg::Sync),
                    Err(mpsc::error::TrySendError::Closed(_))
                )
        });
    }

    /// Says `sync` once on every stream of `sessions`, then closes them.
    pub(crate) fn kick(&self, sessions: &[i64]) {
        let mut map = self.streams();
        for mine in map.values_mut() {
            mine.retain(|e| {
                if !sessions.contains(&e.session) {
                    return true;
                }
                // A full inbox still holds a `sync`; dropping the sender
                // closes the stream either way, and the client's reconnect
                // is answered `401`.
                let _ = e.tx.try_send(Msg::Final);
                false
            });
        }
    }

    /// Closes every stream and refuses new ones.
    pub(crate) fn close_all(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        self.streams().clear();
    }

    fn remove(&self, account: i64, id: u64) {
        let mut map = self.streams();
        if let Some(mine) = map.get_mut(&account) {
            mine.retain(|e| e.id != id);
            if mine.is_empty() {
                map.remove(&account);
            }
        }
    }
}

/// The response body: whatever the stream's task sends.
struct ChannelBody(mpsc::Receiver<Bytes>);

impl HttpBody for ChannelBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0
            .poll_recv(cx)
            .map(|chunk| chunk.map(|b| Ok(Frame::data(b))))
    }
}

fn json_error(status: StatusCode, code: &'static str, retry_after: u64) -> Response {
    (
        status,
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::RETRY_AFTER, retry_after.to_string()),
        ],
        format!(r#"{{"error":"{code}"}}"#),
    )
        .into_response()
}

pub(crate) async fn events(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if state.events.off() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let who = match register::session(&state, &headers).await {
        Ok(who) => who,
        Err(resp) => return resp,
    };
    let (account, session) = (who.account.id, who.session.id);
    if !state.limiter.check(
        &format!("events:{session}"),
        CONNECTS_PER_MIN,
        Duration::from_secs(60),
    ) {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", 60);
    }
    let Ok(stream) = state.events.open(account, session) else {
        return json_error(StatusCode::SERVICE_UNAVAILABLE, "busy", 5);
    };
    let (out, body) = mpsc::channel(QUEUE);
    // The first bytes, so proxies flush the headers at once.
    let _ = out.try_send(Bytes::from_static(KEEPALIVE));
    info!(account, session, "event stream opened");
    tokio::spawn(run(state, account, session, stream, out));
    let mut resp = Response::new(Body::new(ChannelBody(body)));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/event-stream"),
    );
    h.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    h.insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    resp
}

/// One stream: sends `sync` (at most one per `coalesce` window, the rest
/// merged into one at the window's end), keep-alives, and ends when the
/// hub closes it, the client leaves, or the session dies.
async fn run(
    state: Arc<AppState>,
    account: i64,
    session: i64,
    mut stream: EventStream,
    out: mpsc::Sender<Bytes>,
) {
    let limits = &state.cfg.limits;
    let (keepalive, check) = (limits.keepalive, limits.liveness_check);
    let coalesce = state.cfg.coalesce;
    let mut ka = tokio::time::interval_at(Instant::now() + keepalive, keepalive);
    let mut live = tokio::time::interval_at(Instant::now() + check, check);
    ka.set_missed_tick_behavior(MissedTickBehavior::Delay);
    live.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_sent: Option<Instant> = None;
    let mut pending = false;

    let alive = || async {
        match state.db.session_live(session, state.now_ms()).await {
            Ok(live) => live,
            Err(e) => {
                warn!(error = %e, "checking an event stream's session failed");
                true
            }
        }
    };
    let say = |chunk: &'static [u8]| out.try_send(Bytes::from_static(chunk)).is_ok();

    loop {
        let window_end = last_sent.map_or_else(Instant::now, |t| t + coalesce);
        tokio::select! {
            _ = out.closed() => break,
            frame = stream.rx.recv() => match frame {
                None => break,
                Some(Msg::Sync) => {
                    if last_sent.is_some_and(|t| t + coalesce > Instant::now()) {
                        pending = true;
                    } else if alive().await {
                        if !say(SYNC) {
                            break;
                        }
                        pending = false;
                        last_sent = Some(Instant::now());
                    } else {
                        // Revoked (a kick's `Final` may be queued behind
                        // this): the goodbye is sent here, once.
                        say(SYNC);
                        break;
                    }
                }
                Some(Msg::Final) => {
                    // The session is already revoked; this is its goodbye.
                    say(SYNC);
                    break;
                }
            },
            _ = ka.tick() => {
                if !say(KEEPALIVE) {
                    break;
                }
            }
            _ = live.tick() => {
                if !alive().await {
                    break;
                }
            }
            _ = tokio::time::sleep_until(window_end), if pending => {
                pending = false;
                if alive().await {
                    if !say(SYNC) {
                        break;
                    }
                    last_sent = Some(Instant::now());
                } else {
                    say(SYNC);
                    break;
                }
            }
        }
    }
    state.events.remove(account, stream.id);
    info!(account, session, "event stream closed");
}
