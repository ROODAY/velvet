//! The engine singleton and everything that reads or drives it.

use super::account::session_config;
use super::types::*;
use crate::frb_generated::StreamSink;
use chrono::NaiveTime;
use futures::StreamExt;
use once_cell::sync::OnceCell;
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::waiting::{Hold, WaitingEdits};
use velvet_core::{VelvetError, views};

static ENGINE: OnceCell<Engine> = OnceCell::new();
/// Set before `ENGINE`.
static WAITING: OnceCell<WaitingEdits> = OnceCell::new();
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
        .ok_or_else(|| VelvetError::Storage("engine not open".into()).into())
}

fn waiting() -> BridgeResult<&'static WaitingEdits> {
    WAITING
        .get()
        .ok_or_else(|| VelvetError::Storage("engine not open".into()).into())
}

/// Held by what can keep the engine on the network: edits made meanwhile are
/// stored until they have run.
fn hold() -> BridgeResult<Hold<'static>> {
    Ok(waiting()?.hold())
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
    let engine = Engine::open_sqlite(dir.clone().into(), EngineConfig { tz }).await?;
    let _ = WAITING.set(WaitingEdits::open(dir.as_ref(), &engine).await);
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
    Ok(waiting()?.exec(&engine()?, cmd).await?.into())
}

#[flutter_rust_bridge::frb(sync)]
pub fn lists(today: String) -> BridgeResult<Vec<ListSummaryDto>> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(views::lists(&e.snapshot(), today, chrono::Utc::now())
        .into_iter()
        .map(Into::into)
        .collect())
}

#[flutter_rust_bridge::frb(sync)]
pub fn list_view(key: ListKeyDto, today: String) -> BridgeResult<ListViewDto> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(views::list_view(&e.snapshot(), &key.into(), today, chrono::Utc::now())?.into())
}

/// Starred in its sort, with headings for Date, Deadline and Priority.
#[flutter_rust_bridge::frb(sync)]
pub fn starred(today: String) -> BridgeResult<StarredViewDto> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(views::starred(&e.snapshot(), today, chrono::Utc::now()).into())
}

/// The tasks matching `query`, grouped by list. Blank text finds nothing,
/// unless it has priorities or tags.
#[flutter_rust_bridge::frb(sync)]
pub fn search(query: SearchQueryDto, today: String) -> BridgeResult<SearchResultDto> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(velvet_core::search::search(&e.snapshot(), &query.into(), today, chrono::Utc::now()).into())
}

/// Every tag on an open or completed task, in alphabetical order.
#[flutter_rust_bridge::frb(sync)]
pub fn tags() -> BridgeResult<Vec<TagSummaryDto>> {
    let e = engine()?;
    Ok(views::tags(&e.snapshot())
        .into_iter()
        .map(Into::into)
        .collect())
}

/// The priorities of the user's own (any but High, Medium and Low) on open and
/// completed tasks, in alphabetical order.
#[flutter_rust_bridge::frb(sync)]
pub fn own_priorities() -> BridgeResult<Vec<String>> {
    let e = engine()?;
    Ok(views::own_priorities(&e.snapshot()))
}

/// Every open task with a date or a deadline, grouped by day.
#[flutter_rust_bridge::frb(sync)]
pub fn agenda(today: String) -> BridgeResult<AgendaViewDto> {
    let today = parse_date(&today)?;
    let e = engine()?;
    Ok(velvet_core::agenda::agenda(&e.snapshot(), today, chrono::Utc::now()).into())
}

#[flutter_rust_bridge::frb(sync)]
pub fn task(id: String) -> BridgeResult<Option<TaskItemDto>> {
    let id = parse_task_id(&id)?;
    let e = engine()?;
    let index = e.snapshot();
    let now = chrono::Utc::now();
    let today = now.with_timezone(&index.tz).date_naive();
    Ok(views::task(&index, id, today, now).map(Into::into))
}

/// When the views next change within the day (epoch ms), if they do.
#[flutter_rust_bridge::frb(sync)]
pub fn next_change() -> BridgeResult<Option<i64>> {
    let e = engine()?;
    Ok(views::next_change(&e.snapshot(), chrono::Utc::now()).map(|t| t.timestamp_millis()))
}

fn all_day_time(minutes: Option<u32>) -> BridgeResult<Option<NaiveTime>> {
    minutes
        .map(|m| {
            NaiveTime::from_hms_opt(m / 60, m % 60, 0).ok_or_else(|| invalid("bad all-day minutes"))
        })
        .transpose()
}

/// What this device arms at `now_ms`: the tasks that keep reminding, and the
/// single reminders in `[from_ms, to_ms]` that those don't stand for.
#[flutter_rust_bridge::frb(sync)]
pub fn reminder_set(
    now_ms: i64,
    from_ms: i64,
    to_ms: i64,
    all_day_minutes: Option<u32>,
) -> BridgeResult<ReminderSetDto> {
    let all_day_at = all_day_time(all_day_minutes)?;
    let (now, from, to) = (instant(now_ms)?, instant(from_ms)?, instant(to_ms)?);
    let e = engine()?;
    Ok(views::reminder_set(&e.snapshot(), now, from, to, all_day_at).into())
}

/// Reminders firing in `[from_ms, to_ms]`; all-day tasks fire at
/// `all_day_minutes` past local midnight when given.
#[flutter_rust_bridge::frb(sync)]
pub fn reminders(
    from_ms: i64,
    to_ms: i64,
    all_day_minutes: Option<u32>,
) -> BridgeResult<Vec<ReminderDto>> {
    let all_day_at = all_day_time(all_day_minutes)?;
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
    let failed = |m: &str| -> BridgeError { VelvetError::Storage(m.into()).into() };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| failed("cannot start runtime"))?;
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name("velvet-server".into())
        .spawn(move || {
            let _ = tx.send(rt.block_on(make()));
        })
        .map_err(|_| failed("cannot start thread"))?;
    rx.await.map_err(|_| failed("server thread stopped"))?
}

/// Syncs through the session in `cfg`, of the account this device last synced
/// with.
pub async fn sync_session(cfg: SessionConfigDto) -> BridgeResult<SyncResultDto> {
    let c = session_config(cfg)?;
    let _hold = hold()?;
    let out = engine()?.sync_own(c.sync).await?;
    Ok(SyncResultDto {
        changed: out.changed,
        put_back: out.put_back as u32,
    })
}

/// Whether joining the session's account needs a question.
/// `last_client_id` is the uuid of the account this replica last synced
/// with.
pub async fn check_join_session(
    cfg: SessionConfigDto,
    last_client_id: Option<String>,
) -> BridgeResult<JoinCheckDto> {
    let c = session_config(cfg)?;
    let last = last_client_id.as_deref().map(parse_uuid).transpose()?;
    let _hold = hold()?;
    Ok(engine()?.check_join(c.sync, last).await?.into())
}

/// Joins the session's account and syncs. Retry with the same arguments
/// after a failure. With `last_client_id` equal to the account's and a
/// `mode`, it runs that mode (the recovery after `history_mismatch`);
/// `mode` also takes `Rejoin`.
pub async fn join_session(
    cfg: SessionConfigDto,
    last_client_id: Option<String>,
    mode: Option<JoinModeDto>,
) -> BridgeResult<SyncResultDto> {
    let c = session_config(cfg)?;
    let last = last_client_id.as_deref().map(parse_uuid).transpose()?;
    let _hold = hold()?;
    let out = engine()?.join(c.sync, last, mode.map(Into::into)).await?;
    Ok(SyncResultDto {
        changed: out.changed,
        put_back: out.put_back as u32,
    })
}

/// Whether this device had the account under `client_id`, now or before its key
/// was replaced.
pub async fn knows_account(client_id: String) -> BridgeResult<bool> {
    let id = parse_uuid(&client_id)?;
    let _hold = hold()?;
    Ok(engine()?.knows_account(id).await?)
}

/// Replays this device's unsynced edits onto the account's new history
/// (after a key rotation).
pub async fn rejoin(cfg: SessionConfigDto) -> BridgeResult<RejoinDto> {
    let c = session_config(cfg)?;
    let _hold = hold()?;
    let out = engine()?.rejoin(c.sync).await?;
    Ok(RejoinDto {
        changed: out.changed,
        applied: u32::try_from(out.applied).unwrap_or(u32::MAX),
        left_out: u32::try_from(out.left_out).unwrap_or(u32::MAX),
    })
}

/// Uploads this replica to the session's server, which must have no data
/// for the account (the core probes and refuses otherwise: `invalid_input`,
/// or `sync_unreachable` / `sync_rejected` for those answers).
pub async fn upload_session(cfg: SessionConfigDto) -> BridgeResult<SyncResultDto> {
    let c = session_config(cfg)?;
    let e = engine()?;
    let _hold = hold()?;
    // The core probes the server first, which is not `Send`.
    on_own_thread(move || async move {
        let out = e.upload_to_server(c.sync).await?;
        Ok(SyncResultDto {
            changed: out.changed,
            put_back: 0,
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
    let _hold = hold()?;
    on_own_thread(move || async move {
        let p = velvet_core::rotation::prepare(&e, &api, &c.session, &password, &c.sync)
            .await
            .map_err(VelvetError::from)?;
        Ok(p.pending.into())
    })
    .await
}

/// Puts the account back under this device's key (velvet-core's
/// `rotation::put_back`). Returns its new client id.
pub async fn put_back(
    cfg: SessionConfigDto,
    password: String,
    current: String,
) -> BridgeResult<String> {
    let c = session_config(cfg)?;
    let current = parse_uuid(&current)?;
    let e = engine()?;
    let api = super::account::api(&c.server)?;
    let _hold = hold()?;
    on_own_thread(move || async move {
        let (id, _) =
            velvet_core::rotation::put_back(&e, &api, &c.session, &password, &c.sync, current)
                .await?;
        Ok(id.to_string())
    })
    .await
}

/// Empties this device's storage (unsynced changes included).
pub async fn clear() -> BridgeResult<()> {
    Ok(engine()?.clear().await?)
}

/// Whether this replica holds a live task or list (the cross-account
/// question's "has local data").
#[flutter_rust_bridge::frb(sync)]
pub fn has_local_data() -> BridgeResult<bool> {
    let idx = engine()?.snapshot();
    Ok(idx
        .tasks
        .values()
        .any(|t| t.status != velvet_core::TaskStatus::Deleted)
        || idx.lists.values().any(|l| !l.deleted))
}

/// The server an unfinished `upload_session` is for (normalized), if any.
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
            nag: None,
            priority: None,
            tags: vec![],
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
        assert!(has_local_data().unwrap(), "a live task is local data");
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
    async fn search_agenda_and_starred_sort_through_the_bridge() {
        open_for_test().await;
        let today = chrono::Utc::now().date_naive();
        let ymd = today.to_string();
        let t = |title: &str, deadline: Option<String>, starred: bool| {
            let CommandDto::AddTask(mut n) = new_task(title) else {
                unreachable!()
            };
            n.deadline = deadline.clone();
            n.starred = starred;
            CommandDto::AddTask(n)
        };
        let soon = (today + chrono::Days::new(3)).to_string();
        exec(t("Zebra bridgecheck", Some(soon.clone()), true))
            .await
            .unwrap();
        exec(t("Apple bridgecheck", None, true)).await.unwrap();

        let found = search(
            SearchQueryDto {
                text: "BRIDGECHECK".into(),
                status: SearchStatusDto::Open,
                fields: SearchInDto::Title,
                lists: None,
                priorities: None,
                tags: None,
            },
            ymd.clone(),
        )
        .unwrap();
        let titles: Vec<_> = found
            .groups
            .iter()
            .flat_map(|g| g.open.iter().map(|h| h.task.title.as_str()))
            .collect();
        assert!(titles.contains(&"Zebra bridgecheck"));
        assert!(titles.contains(&"Apple bridgecheck"));

        let ag = agenda(ymd.clone()).unwrap();
        let row = ag
            .days
            .iter()
            .flat_map(|d| &d.rows)
            .find(|r| r.task.title == "Zebra bridgecheck")
            .expect("deadline row");
        assert_eq!(row.kind, AgendaKindDto::Deadline);
        assert_eq!(row.day, soon);
        assert!(ag.days.iter().any(|d| d.heading == HeadingDto::Today));

        exec(CommandDto::SetStarredSort {
            sort: SortModeDto::Title,
        })
        .await
        .unwrap();
        let s = starred(ymd).unwrap();
        assert_eq!(s.sort, SortModeDto::Title);
        let order: Vec<_> = s
            .open
            .iter()
            .map(|n| n.task.title.as_str())
            .filter(|t| t.ends_with("bridgecheck"))
            .collect();
        assert_eq!(order, ["Apple bridgecheck", "Zebra bridgecheck"]);
    }

    #[tokio::test]
    async fn tags_and_priorities_through_the_bridge() {
        open_for_test().await;
        let today = chrono::Utc::now().date_naive().to_string();
        let CommandDto::AddTask(mut n) = new_task("tagcheck") else {
            unreachable!()
        };
        n.priority = Some("H".into());
        n.tags = vec!["bridge-b".into(), "bridge-a".into()];
        let CommandOutputDto::Task(id) = exec(CommandDto::AddTask(n)).await.unwrap() else {
            panic!("expected Task")
        };
        assert_eq!(
            task(id.clone()).unwrap().unwrap().tags,
            ["bridge-a", "bridge-b"]
        );

        let rename = |merge| CommandDto::RenameTag {
            tag: "bridge-a".into(),
            name: "bridge-b".into(),
            merge,
        };
        let refused = exec(rename(false)).await.unwrap_err();
        assert_eq!(refused.kind, "duplicate_tag_name");
        let merged = exec(rename(true)).await.unwrap();
        assert_eq!(merged, CommandOutputDto::Count(1));
        let all = tags().unwrap();
        let ours: Vec<_> = all
            .iter()
            .filter(|t| t.name.starts_with("bridge"))
            .collect();
        assert_eq!(ours.len(), 1);
        assert_eq!((ours[0].open_count, ours[0].total_count), (1, 1));

        let query = SearchQueryDto {
            text: String::new(),
            status: SearchStatusDto::Open,
            fields: SearchInDto::Title,
            lists: None,
            priorities: Some(vec![Some("H".into())]),
            tags: Some(vec!["bridge-b".into()]),
        };
        let found = search(query, today).unwrap();
        assert_eq!(found.groups[0].open[0].task.id, id);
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
