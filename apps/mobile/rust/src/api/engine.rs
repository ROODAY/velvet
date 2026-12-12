//! The engine singleton and everything that reads or drives it.

use super::account::session_config;
use super::types::*;
use crate::frb_generated::StreamSink;
use chrono::NaiveTime;
use futures::StreamExt;
use once_cell::sync::OnceCell;
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::sync::{ServerUrl, SyncConfig, SyncKey};
use prio_core::{PrioError, views};

static ENGINE: OnceCell<Engine> = OnceCell::new();
/// Serialises the first opens so racing callers open the store once.
static OPEN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How many times the store was really opened (tests and debug builds).
#[cfg(any(test, debug_assertions))]
static OPEN_COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How many times the store was really opened in this process. Counted in
/// debug builds and tests only; a release build always reports 0.
#[flutter_rust_bridge::frb(sync)]
pub fn debug_open_count() -> u32 {
    #[cfg(any(test, debug_assertions))]
    return OPEN_COUNT.load(std::sync::atomic::Ordering::SeqCst);
    #[cfg(not(any(test, debug_assertions)))]
    0
}

fn engine() -> BridgeResult<Engine> {
    ENGINE
        .get()
        .cloned()
        .ok_or_else(|| PrioError::Storage("engine not open".into()).into())
}

/// Opens the engine over SQLite in `dir`, once per process. Later calls (any
/// `dir`) do nothing and succeed.
pub async fn open_engine(dir: String, tz: String) -> BridgeResult<()> {
    if ENGINE.get().is_some() {
        return Ok(());
    }
    let _guard = OPEN_LOCK.lock().await;
    if ENGINE.get().is_some() {
        return Ok(());
    }
    let tz = parse_tz(&tz)?;
    let engine = Engine::open_sqlite(dir.into(), EngineConfig { tz }).await?;
    #[cfg(any(test, debug_assertions))]
    OPEN_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _ = ENGINE.set(engine);
    Ok(())
}

/// Switches the time zone (IANA name).
pub async fn set_tz(tz: String) -> BridgeResult<()> {
    let tz = parse_tz(&tz)?;
    Ok(engine()?.set_tz(tz).await?)
}

pub async fn exec(cmd: CommandDto) -> BridgeResult<CommandOutputDto> {
    let cmd = Command::try_from(cmd)?;
    Ok(engine()?.exec(cmd).await?.into())
}

#[flutter_rust_bridge::frb(sync)]
pub fn lists(today: String) -> BridgeResult<Vec<ListSummaryDto>> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(views::lists(&e.snapshot(), today)
        .into_iter()
        .map(Into::into)
        .collect())
}

#[flutter_rust_bridge::frb(sync)]
pub fn list_view(key: ListKeyDto, today: String) -> BridgeResult<ListViewDto> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(views::list_view(&e.snapshot(), &key.into(), today)?.into())
}

#[flutter_rust_bridge::frb(sync)]
pub fn starred(today: String) -> BridgeResult<Vec<TaskItemDto>> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(views::starred_view(&e.snapshot(), today)
        .into_iter()
        .map(Into::into)
        .collect())
}

#[flutter_rust_bridge::frb(sync)]
pub fn task(id: String) -> BridgeResult<Option<TaskItemDto>> {
    let id = parse_task_id(&id)?;
    let e = engine()?;
    Ok(views::task(&e.snapshot(), id).map(Into::into))
}

/// Reminders firing in `[from_ms, to_ms]`; all-day tasks fire at
/// `all_day_minutes` past local midnight when given.
#[flutter_rust_bridge::frb(sync)]
pub fn reminders(
    from_ms: i64,
    to_ms: i64,
    all_day_minutes: Option<u32>,
) -> BridgeResult<Vec<ReminderDto>> {
    let all_day_at = all_day_minutes
        .map(|m| {
            NaiveTime::from_hms_opt(m / 60, m % 60, 0).ok_or_else(|| invalid("bad all-day minutes"))
        })
        .transpose()?;
    let (from, to) = (instant(from_ms)?, instant(to_ms)?);
    let e = engine()?;
    Ok(views::reminders(&e.snapshot(), from, to, all_day_at)
        .into_iter()
        .map(Into::into)
        .collect())
}

#[flutter_rust_bridge::frb(sync)]
pub fn revision() -> BridgeResult<u64> {
    Ok(engine()?.revision())
}

/// Calls `emit(revision)` for every item of `rx` until it ends or `emit`
/// returns `false` (the listener went away).
pub(crate) fn forward_changes(
    rx: futures::channel::mpsc::UnboundedReceiver<u64>,
    mut emit: impl FnMut(u64) -> bool,
) {
    futures::executor::block_on(async move {
        let mut rx = rx;
        while let Some(rev) = rx.next().await {
            if !emit(rev) {
                break;
            }
        }
    });
}

/// Subscribes to engine changes and forwards each revision to `emit` on a
/// new thread, until `emit` returns `false`. Each call adds a subscriber.
pub(crate) fn spawn_watch(emit: impl FnMut(u64) -> bool + Send + 'static) -> BridgeResult<()> {
    let rx = engine()?.subscribe();
    std::thread::spawn(move || forward_changes(rx, emit));
    Ok(())
}

/// Streams the engine revision after every change. The Dart side subscribes
/// once and fans out. The forwarding thread ends at the first revision after
/// the listener is gone.
pub fn watch_changes(sink: StreamSink<u64>) -> BridgeResult<()> {
    spawn_watch(move |rev| sink.add(rev).is_ok())
}

/// Runs a future that is not `Send` (anything that talks to a sync server
/// outside the engine: TaskChampion's server futures are not `Send`) on a
/// thread of its own, for the bridge's `Send` async functions. The future is
/// built on that thread.
pub(crate) async fn on_own_thread<T, Fut>(
    make: impl FnOnce() -> Fut + Send + 'static,
) -> BridgeResult<T>
where
    T: Send + 'static,
    Fut: std::future::Future<Output = BridgeResult<T>>,
{
    let failed = |m: &str| -> BridgeError { PrioError::Storage(m.into()).into() };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| failed("cannot start runtime"))?;
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name("prio-server".into())
        .spawn(move || {
            let _ = tx.send(rt.block_on(make()));
        })
        .map_err(|_| failed("cannot start thread"))?;
    rx.await.map_err(|_| failed("server thread stopped"))?
}

/// The sync configuration for `key`'s account on `server` (phones avoid
/// snapshots). The key's own URL is not used: the device's server setting is
/// the only one that counts.
fn key_config(server: &str, key: &str) -> Result<SyncConfig, PrioError> {
    Ok(SyncKey::decode(key)?.config(&ServerUrl::parse(server)?, true))
}

/// Syncs `key`'s account with `server`.
pub async fn sync(server: String, key: String) -> BridgeResult<SyncResultDto> {
    let cfg = key_config(&server, &key)?;
    let out = engine()?.sync(cfg).await?;
    Ok(SyncResultDto {
        changed: out.changed,
    })
}

/// Whether joining `key` on `server` needs a question. `last_client_id` is
/// the uuid of the account this replica last synced with.
pub async fn check_join(
    server: String,
    key: String,
    last_client_id: Option<String>,
) -> BridgeResult<JoinCheckDto> {
    let cfg = key_config(&server, &key)?;
    let last = last_client_id.as_deref().map(parse_uuid).transpose()?;
    Ok(engine()?.check_join(cfg, last).await?.into())
}

/// Joins `key` on `server` and syncs. Retry with the same arguments after a
/// failure. With `last_client_id` equal to the key's account and a `mode`,
/// it runs that mode (the recovery after `history_mismatch`).
pub async fn join(
    server: String,
    key: String,
    last_client_id: Option<String>,
    mode: Option<JoinModeDto>,
) -> BridgeResult<SyncResultDto> {
    let cfg = key_config(&server, &key)?;
    let last = last_client_id.as_deref().map(parse_uuid).transpose()?;
    let out = engine()?.join(cfg, last, mode.map(Into::into)).await?;
    Ok(SyncResultDto {
        changed: out.changed,
    })
}

/// Uploads this replica to `server`, which must have no data for `key`'s
/// account (the core probes and refuses otherwise: `invalid_input`, or
/// `sync_unreachable` / `sync_rejected` for those answers).
pub async fn upload_to_server(server: String, key: String) -> BridgeResult<SyncResultDto> {
    let cfg = key_config(&server, &key)?;
    let e = engine()?;
    // The core probes the server first, which is not `Send`.
    on_own_thread(move || async move {
        let out = e.upload_to_server(cfg).await?;
        Ok(SyncResultDto {
            changed: out.changed,
        })
    })
    .await
}

/// Syncs through the session in `cfg`.
pub async fn sync_session(cfg: SessionConfigDto) -> BridgeResult<SyncResultDto> {
    let c = session_config(cfg)?;
    let out = engine()?.sync(c.sync).await?;
    Ok(SyncResultDto {
        changed: out.changed,
    })
}

/// [`check_join`] through a session.
pub async fn check_join_session(
    cfg: SessionConfigDto,
    last_client_id: Option<String>,
) -> BridgeResult<JoinCheckDto> {
    let c = session_config(cfg)?;
    let last = last_client_id.as_deref().map(parse_uuid).transpose()?;
    Ok(engine()?.check_join(c.sync, last).await?.into())
}

/// [`join`] through a session; `mode` also takes `Rejoin`.
pub async fn join_session(
    cfg: SessionConfigDto,
    last_client_id: Option<String>,
    mode: Option<JoinModeDto>,
) -> BridgeResult<SyncResultDto> {
    let c = session_config(cfg)?;
    let last = last_client_id.as_deref().map(parse_uuid).transpose()?;
    let out = engine()?.join(c.sync, last, mode.map(Into::into)).await?;
    Ok(SyncResultDto {
        changed: out.changed,
    })
}

/// Replays this device's unsynced edits onto the account's new history
/// (after a key rotation).
pub async fn rejoin(cfg: SessionConfigDto) -> BridgeResult<RejoinDto> {
    let c = session_config(cfg)?;
    let out = engine()?.rejoin(c.sync).await?;
    Ok(RejoinDto {
        changed: out.changed,
        applied: u32::try_from(out.applied).unwrap_or(u32::MAX),
    })
}

/// [`upload_to_server`] through a session.
pub async fn upload_session(cfg: SessionConfigDto) -> BridgeResult<SyncResultDto> {
    let c = session_config(cfg)?;
    let e = engine()?;
    // The core probes the server first, which is not `Send`.
    on_own_thread(move || async move {
        let out = e.upload_to_server(c.sync).await?;
        Ok(SyncResultDto {
            changed: out.changed,
        })
    })
    .await
}

/// Starts a key rotation and uploads the account's tasks under a new key
/// (`rotation::prepare`). Keep the pending key until `rotate_commit` says
/// what happened. A failure changed nothing on this device.
pub async fn rotate_prepare(
    cfg: SessionConfigDto,
    password: String,
) -> BridgeResult<PendingKeyDto> {
    let c = session_config(cfg)?;
    let e = engine()?;
    let api = super::account::api(&c.server)?;
    on_own_thread(move || async move {
        let p = prio_core::rotation::prepare(&e, &api, &c.session, &password, &c.sync)
            .await
            .map_err(PrioError::from)?;
        Ok(p.pending.into())
    })
    .await
}

/// Empties this device's storage (unsynced changes included).
pub async fn clear() -> BridgeResult<()> {
    Ok(engine()?.clear().await?)
}

/// The server an unfinished `upload_to_server` is for (normalized), if any.
/// While there is one, syncs and joins to it retry the upload; to any other
/// server they fail with `upload_pending`, except a `KeepRemote` join.
pub async fn pending_upload() -> BridgeResult<Option<String>> {
    Ok(engine()?.pending_upload().await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens the shared test engine (UTC, a store that lives for the process).
    pub(crate) async fn open_for_test() {
        let dir = tempfile::tempdir().unwrap().keep();
        open_engine(dir.to_string_lossy().into_owned(), "UTC".into())
            .await
            .unwrap();
    }

    fn new_task(title: &str) -> CommandDto {
        CommandDto::AddTask(NewTaskDto {
            list: ListKeyDto::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        })
    }

    #[tokio::test]
    async fn second_open_returns_same_engine() {
        // Racing first opens, from two threads with two runtimes and two dirs.
        let dirs: Vec<_> = (0..2)
            .map(|_| tempfile::tempdir().unwrap().keep())
            .collect();
        let handles: Vec<_> = dirs
            .into_iter()
            .map(|d| {
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .build()
                        .unwrap()
                        .block_on(open_engine(d.to_string_lossy().into_owned(), "UTC".into()))
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap().unwrap();
        }
        // A later open with yet another dir is a no-op.
        open_for_test().await;
        assert_eq!(debug_open_count(), 1);

        let out = exec(new_task("one store")).await.unwrap();
        let CommandOutputDto::Task(id) = out else {
            panic!("expected Task")
        };
        let found = task(id).unwrap().expect("task visible");
        assert_eq!(found.title, "one store");
        assert!(!lists("2026-12-04".into()).unwrap().is_empty());
    }

    #[tokio::test]
    async fn bad_inputs_through_functions_are_invalid_input() {
        open_for_test().await;
        assert_eq!(
            lists("2026-13-01".into()).unwrap_err().kind,
            "invalid_input"
        );
        assert_eq!(task("x".into()).unwrap_err().kind, "invalid_input");
        assert_eq!(
            set_tz("Mars/Base".into()).await.unwrap_err().kind,
            "invalid_input"
        );
        assert_eq!(
            reminders(i64::MAX, 0, None).unwrap_err().kind,
            "invalid_input"
        );
    }

    #[tokio::test]
    async fn watch_forwarding_delivers_revisions() {
        open_for_test().await;
        let (tx, got) = std::sync::mpsc::channel();
        spawn_watch(move |rev| tx.send(rev).is_ok()).unwrap();
        exec(new_task("watched")).await.unwrap();
        let rev = got
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        assert!(rev >= 1 && rev <= revision().unwrap());
    }

    #[test]
    fn api_futures_are_send() {
        fn send<T: Send>(_: T) {}
        send(open_engine(String::new(), String::new()));
        send(exec(CommandDto::Undo));
        send(sync(String::new(), String::new()));
        send(check_join(String::new(), String::new(), None));
        send(join(String::new(), String::new(), None, None));
        send(upload_to_server(String::new(), String::new()));
        send(super::super::keys::probe_server(
            String::new(),
            String::new(),
        ));
        send(super::super::keys::check_moved(
            String::new(),
            String::new(),
        ));
        send(set_tz(String::new()));

        use super::super::account as a;
        let cfg = || SessionConfigDto {
            server: String::new(),
            token: String::new(),
            client_id: String::new(),
            key: String::new(),
            key_format: 2,
        };
        let s = String::new;
        send(sync_session(cfg()));
        send(check_join_session(cfg(), None));
        send(join_session(cfg(), None, None));
        send(rejoin(cfg()));
        send(upload_session(cfg()));
        send(rotate_prepare(cfg(), s()));
        send(clear());
        send(super::super::keys::check_moved_session(cfg()));
        send(a::account_info(s()));
        send(a::signup(s(), s(), s(), s(), None));
        send(a::login(s(), s(), s(), s()));
        send(a::redeem(s(), s(), s()));
        send(a::logout(s(), s()));
        send(a::me(s(), s()));
        send(a::sessions(s(), s()));
        send(a::revoke_session(s(), s(), 0));
        send(a::create_token(
            s(),
            s(),
            s(),
            vec![],
            TokenExpiryDto::Never,
        ));
        send(a::change_password(s(), s(), s(), s(), vec![]));
        send(a::check_password(s(), s(), s()));
        send(a::set_taskwarrior(s(), s(), true));
        send(a::verify_resend(s(), s()));
        send(a::reset_request(s(), s()));
        send(a::pair(s(), s()));
        send(a::rotate_abort(s(), s(), s()));
        send(a::rotate_commit(
            s(),
            s(),
            s(),
            PendingKeyDto {
                client_id: s(),
                old_client_id: s(),
                key: s(),
            },
        ));
        send(a::delete_account(s(), s(), s()));
        send(a::probe_session(cfg()));
        send(a::check_session_key(cfg()));
    }
}
