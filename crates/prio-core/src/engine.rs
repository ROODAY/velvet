//! The engine actor: one owner task holds the [`Store`], handles commands and
//! syncs strictly in arrival order, and publishes immutable [`Index`]
//! snapshots that readers clone without ever waiting on the owner.

use crate::error::{PrioError, Result};
use crate::index::Index;
use crate::model::{ImportReport, ListKey, MoveTo, NewTask, SortMode, TaskId, TaskPatch};
use crate::store::Store;
use crate::sync::{SyncConfig, SyncOutcome};
use chrono_tz::Tz;
use futures::channel::{mpsc, oneshot};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use taskchampion::storage::Storage;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum Command {
    CreateList { name: String },
    RenameList { list: ListKey, name: String },
    DeleteList { list: ListKey },
    MoveList { list: ListKey, to_index: usize },
    SetListSort { list: ListKey, sort: SortMode },
    AddTask(NewTask),
    UpdateTask { id: TaskId, patch: TaskPatch },
    MoveTask { id: TaskId, to: MoveTo },
    Complete { id: TaskId },
    Uncomplete { id: TaskId },
    DeleteTask { id: TaskId },
    DeleteCompleted { list: ListKey },
    Undo,
    ImportGoogle { json: String },
    ExportJson,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum CommandOutput {
    Done,
    List(ListKey),
    Task(TaskId),
    Successor(Option<TaskId>),
    Count(usize),
    Undone(bool),
    Import(ImportReport),
    Export(String),
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub tz: Tz,
}

impl EngineConfig {
    /// The system time zone, or UTC when it cannot be determined.
    pub fn local() -> EngineConfig {
        let tz = iana_time_zone::get_timezone()
            .ok()
            .and_then(|name| name.parse::<Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        EngineConfig { tz }
    }
}

enum Msg {
    Exec(Command, oneshot::Sender<Result<CommandOutput>>),
    Sync(SyncConfig, oneshot::Sender<Result<SyncOutcome>>),
    SetTz(Tz, oneshot::Sender<Result<()>>),
}

struct Shared {
    snapshot: RwLock<Arc<Index>>,
    revision: AtomicU64,
    subscribers: Mutex<Vec<mpsc::UnboundedSender<u64>>>,
    #[cfg(all(test, feature = "native"))]
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Shared {
    fn new(index: Arc<Index>) -> Shared {
        Shared {
            snapshot: RwLock::new(index),
            revision: AtomicU64::new(0),
            subscribers: Mutex::new(Vec::new()),
            #[cfg(all(test, feature = "native"))]
            thread: Mutex::new(None),
        }
    }

    /// Replaces the snapshot, bumps the revision and tells subscribers.
    fn publish(&self, index: Arc<Index>) {
        *self.snapshot.write().unwrap_or_else(|e| e.into_inner()) = index;
        let rev = self.revision.fetch_add(1, Ordering::SeqCst) + 1;
        self.subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|s| s.unbounded_send(rev).is_ok());
    }
}

/// Cheap, cloneable handle to the engine.
#[derive(Clone)]
pub struct Engine {
    tx: mpsc::UnboundedSender<Msg>,
    shared: Arc<Shared>,
}

fn stopped() -> PrioError {
    PrioError::Storage("engine stopped".into())
}

impl Engine {
    /// The current snapshot. Never waits for the owner.
    pub fn snapshot(&self) -> Arc<Index> {
        self.shared
            .snapshot
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Number of snapshots published since the engine opened.
    pub fn revision(&self) -> u64 {
        self.shared.revision.load(Ordering::SeqCst)
    }

    /// Receives the new revision after every published snapshot.
    pub fn subscribe(&self) -> mpsc::UnboundedReceiver<u64> {
        let (tx, rx) = mpsc::unbounded();
        self.shared
            .subscribers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(tx);
        rx
    }

    pub async fn exec(&self, cmd: Command) -> Result<CommandOutput> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Exec(cmd, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    pub async fn sync(&self, cfg: SyncConfig) -> Result<SyncOutcome> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Sync(cfg, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Switches the time zone. Republishes only if it differs from the current one.
    pub async fn set_tz(&self, tz: Tz) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::SetTz(tz, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Engine over fresh in-memory storage (tests, previews).
    pub async fn open_in_memory(cfg: EngineConfig) -> Result<Engine> {
        Self::start(cfg.tz, || async {
            Ok(taskchampion::storage::inmemory::InMemoryStorage::new())
        })
        .await
    }

    /// Engine over SQLite storage in `dir`, owned by a dedicated thread.
    #[cfg(feature = "native")]
    pub async fn open_sqlite(dir: std::path::PathBuf, cfg: EngineConfig) -> Result<Engine> {
        Self::start(cfg.tz, move || async move {
            std::fs::create_dir_all(&dir)
                .map_err(|e| PrioError::Storage(format!("cannot create {}: {e}", dir.display())))?;
            Ok(taskchampion::SqliteStorage::new(
                dir,
                taskchampion::storage::AccessMode::ReadWrite,
                true,
            )
            .await?)
        })
        .await
    }

    /// Engine over IndexedDB storage, owned by a local task.
    #[cfg(target_arch = "wasm32")]
    pub async fn open_indexeddb(db_name: &str, cfg: EngineConfig) -> Result<Engine> {
        let name = db_name.to_string();
        Self::start(cfg.tz, move || async move {
            Ok(taskchampion::IndexedDbStorage::new(name).await?)
        })
        .await
    }

    /// Spawns the owner, which creates the storage and store itself (they
    /// need not be `Send`), and waits until opening succeeded or failed.
    async fn start<S, F, Fut>(tz: Tz, make: F) -> Result<Engine>
    where
        S: Storage + 'static,
        F: FnOnce() -> Fut + MaybeSend + 'static,
        Fut: Future<Output = Result<S>> + 'static,
    {
        let (tx, rx) = mpsc::unbounded();
        let (ready_tx, ready_rx) = oneshot::channel::<Result<Arc<Shared>>>();
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(run_owner(make, tz, rx, ready_tx));
        #[cfg(not(target_arch = "wasm32"))]
        let thread = spawn_thread(move || run_owner(make, tz, rx, ready_tx))?;
        let shared = ready_rx.await.map_err(|_| stopped())??;
        #[cfg(all(test, feature = "native"))]
        {
            *shared.thread.lock().unwrap() = Some(thread);
        }
        #[cfg(all(not(test), not(target_arch = "wasm32")))]
        drop(thread);
        Ok(Engine { tx, shared })
    }

    #[cfg(test)]
    fn from_parts_for_test(tx: mpsc::UnboundedSender<Msg>) -> Engine {
        Engine {
            tx,
            shared: Arc::new(Shared::new(Arc::new(Index::from_records(
                [],
                chrono_tz::UTC,
            )))),
        }
    }

    #[cfg(all(test, feature = "native"))]
    fn take_thread_for_test(&self) -> Option<std::thread::JoinHandle<()>> {
        self.shared.thread.lock().unwrap().take()
    }
}

/// `Send` on native (the owner runs on its own thread), nothing on wasm.
#[cfg(not(target_arch = "wasm32"))]
trait MaybeSend: Send {}
#[cfg(not(target_arch = "wasm32"))]
impl<T: Send> MaybeSend for T {}
#[cfg(target_arch = "wasm32")]
trait MaybeSend {}
#[cfg(target_arch = "wasm32")]
impl<T> MaybeSend for T {}

/// Runs the owner on a new thread. The future is built on that thread, so
/// it may hold non-`Send` state such as the store.
#[cfg(not(target_arch = "wasm32"))]
fn spawn_thread<Fut: Future<Output = ()>>(
    body: impl FnOnce() -> Fut + Send + 'static,
) -> Result<std::thread::JoinHandle<()>> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| PrioError::Storage(format!("cannot start runtime: {e}")))?;
    std::thread::Builder::new()
        .name("prio-engine".into())
        .spawn(move || rt.block_on(body()))
        .map_err(|e| PrioError::Storage(format!("cannot start engine thread: {e}")))
}

/// Opens the store, reports the outcome, then serves messages.
async fn run_owner<S, F, Fut>(
    make: F,
    tz: Tz,
    rx: mpsc::UnboundedReceiver<Msg>,
    ready_tx: oneshot::Sender<Result<Arc<Shared>>>,
) where
    S: Storage,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<S>>,
{
    let store = match make().await {
        Ok(storage) => Store::open(storage, tz).await,
        Err(e) => Err(e),
    };
    match store {
        Ok(store) => {
            let shared = Arc::new(Shared::new(store.index_arc()));
            let _ = ready_tx.send(Ok(shared.clone()));
            owner_loop(store, rx, shared).await;
        }
        Err(e) => {
            let _ = ready_tx.send(Err(e));
        }
    }
}

/// Handles messages in arrival order until every `Engine` handle is gone.
async fn owner_loop<S: Storage>(
    mut store: Store<S>,
    mut rx: mpsc::UnboundedReceiver<Msg>,
    shared: Arc<Shared>,
) {
    use futures::StreamExt;
    // Publish only when the index really differs from the last published one,
    // so a no-op command costs subscribers nothing.
    let mut published = store.index_arc();
    let mut publish_if_changed = |store: &Store<S>| {
        let now = store.index_arc();
        if !Arc::ptr_eq(&now, &published) && *now != *published {
            published = now.clone();
            shared.publish(now);
        }
    };
    while let Some(msg) = rx.next().await {
        match msg {
            Msg::Exec(cmd, reply) => {
                let out = run_command(&mut store, cmd).await;
                publish_if_changed(&store);
                let _ = reply.send(out);
            }
            Msg::Sync(cfg, reply) => {
                let out = store.sync(&cfg).await;
                publish_if_changed(&store);
                let _ = reply.send(out);
            }
            Msg::SetTz(tz, reply) => {
                let out = store.set_tz(tz).await;
                publish_if_changed(&store);
                let _ = reply.send(out);
            }
        }
    }
}

async fn run_command<S: Storage>(store: &mut Store<S>, cmd: Command) -> Result<CommandOutput> {
    use CommandOutput as O;
    Ok(match cmd {
        Command::CreateList { name } => O::List(store.create_list(&name).await?),
        Command::RenameList { list, name } => O::List(store.rename_list(&list, &name).await?),
        Command::DeleteList { list } => {
            store.delete_list(&list).await?;
            O::Done
        }
        Command::MoveList { list, to_index } => {
            store.move_list(&list, to_index).await?;
            O::Done
        }
        Command::SetListSort { list, sort } => {
            store.set_list_sort(&list, sort).await?;
            O::Done
        }
        Command::AddTask(t) => O::Task(store.add_task(t).await?),
        Command::UpdateTask { id, patch } => {
            store.update_task(id, patch).await?;
            O::Done
        }
        Command::MoveTask { id, to } => {
            store.move_task(id, to).await?;
            O::Done
        }
        Command::Complete { id } => O::Successor(store.complete(id).await?),
        Command::Uncomplete { id } => {
            store.uncomplete(id).await?;
            O::Done
        }
        Command::DeleteTask { id } => {
            store.delete_task(id).await?;
            O::Done
        }
        Command::DeleteCompleted { list } => O::Count(store.delete_completed(&list).await?),
        Command::Undo => O::Undone(store.undo().await?),
        Command::ImportGoogle { json } => O::Import(store.import_google(&json).await?),
        Command::ExportJson => O::Export(store.export_json().await?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ListKey, NewTask};
    use futures::StreamExt;
    use futures::future::join_all;
    #[cfg(feature = "native")]
    use std::time::{Duration, Instant};

    fn cfg() -> EngineConfig {
        EngineConfig { tz: chrono_tz::UTC }
    }

    fn new_task(title: &str) -> NewTask {
        NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        }
    }

    #[test]
    fn engine_is_send_sync_clone() {
        fn check<T: Clone + Send + Sync>() {}
        check::<Engine>();
    }

    #[tokio::test]
    async fn concurrent_execs_are_serialized() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let results =
            join_all((0..50).map(|i| e.exec(Command::AddTask(new_task(&format!("t{i}")))))).await;
        assert!(results.iter().all(|r| r.is_ok()));
        assert_eq!(e.snapshot().tasks.len(), 50);
        assert_eq!(e.revision(), 50);
    }

    #[tokio::test]
    async fn set_tz_rebuilds_views() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let kiritimati: Tz = "Pacific/Kiritimati".parse().unwrap();
        let today = chrono::Utc::now().with_timezone(&kiritimati).date_naive();
        let mut t = new_task("dated");
        t.when = Some(crate::When::AllDay(today));
        e.exec(Command::AddTask(t)).await.unwrap();
        let before = e.revision();
        assert_eq!(e.snapshot().tz, chrono_tz::UTC);
        e.set_tz(kiritimati).await.unwrap();
        assert_eq!(e.snapshot().tz, kiritimati);
        assert_eq!(e.revision(), before + 1);
        e.set_tz(kiritimati).await.unwrap();
        assert_eq!(e.revision(), before + 1, "same zone does not republish");
    }

    #[tokio::test]
    async fn noop_command_does_not_publish() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let rename = || Command::RenameList {
            list: ListKey::MyTasks,
            name: "Inbox".into(),
        };
        e.exec(rename()).await.unwrap();
        let before = e.revision();
        e.exec(rename()).await.unwrap();
        assert_eq!(e.revision(), before);
    }

    #[tokio::test]
    async fn import_then_export_through_engine() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let json = include_str!("../tests/fixtures/google_takeout_small.json").to_string();
        let CommandOutput::Import(r) = e.exec(Command::ImportGoogle { json }).await.unwrap() else {
            panic!("expected an import report")
        };
        assert_eq!(r.tasks_created, 5);
        assert_eq!(e.snapshot().tasks.len(), 5);
        assert_eq!(e.revision(), 1, "import publishes");
        let CommandOutput::Export(out) = e.exec(Command::ExportJson).await.unwrap() else {
            panic!("expected an export")
        };
        assert_eq!(e.revision(), 1, "export does not publish");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        // meta + 1 list + 5 tasks
        assert_eq!(v["records"].as_array().unwrap().len(), 7);
        let bad = e
            .exec(Command::ImportGoogle {
                json: "nope".into(),
            })
            .await;
        assert!(matches!(bad, Err(PrioError::InvalidInput(_))));
        assert_eq!(e.revision(), 1);
    }

    #[tokio::test]
    async fn subscribers_get_revisions() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let mut rx = e.subscribe();
        e.exec(Command::CreateList { name: "A".into() })
            .await
            .unwrap();
        // A failed command publishes nothing.
        assert!(
            e.exec(Command::CreateList { name: "a".into() })
                .await
                .is_err()
        );
        e.exec(Command::AddTask(new_task("x"))).await.unwrap();
        // Export never publishes.
        let _ = e.exec(Command::ExportJson).await;
        // Undo that reverts something publishes; one with nothing to undo does not.
        assert_eq!(
            e.exec(Command::Undo).await.unwrap(),
            CommandOutput::Undone(true)
        );
        assert_eq!(
            e.exec(Command::Undo).await.unwrap(),
            CommandOutput::Undone(true)
        );
        assert_eq!(
            e.exec(Command::Undo).await.unwrap(),
            CommandOutput::Undone(false)
        );
        assert_eq!(rx.next().await, Some(1));
        assert_eq!(rx.next().await, Some(2));
        assert_eq!(rx.next().await, Some(3));
        assert_eq!(rx.next().await, Some(4));
        assert_eq!(e.revision(), 4);
        assert!(rx.try_recv().is_err(), "no further revisions");
        // Dropped subscribers are pruned without disturbing others.
        let rx2 = e.subscribe();
        drop(rx2);
        e.exec(Command::CreateList { name: "B".into() })
            .await
            .unwrap();
        assert_eq!(rx.next().await, Some(5));
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn snapshot_readable_during_sync() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("before"))).await.unwrap();
        let sync_cfg = crate::sync::SyncKey::generate(&url).config(false);
        let mut fut = Box::pin(e.sync(sync_cfg));
        assert!(futures::poll!(fut.as_mut()).is_pending());
        // Wait until the owner is really talking to the listener.
        let deadline = Instant::now() + Duration::from_secs(3);
        let _conn = loop {
            match listener.accept() {
                Ok(c) => break c,
                Err(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) => panic!("sync never connected: {e}"),
            }
        };
        assert!(futures::poll!(fut.as_mut()).is_pending());
        let start = Instant::now();
        let snap = e.snapshot();
        assert!(start.elapsed() < Duration::from_millis(50));
        assert_eq!(snap.tasks.len(), 1);
        assert_eq!(e.revision(), 1);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn dropped_engine_stops_thread() {
        let dir = std::env::temp_dir().join(format!("prio-engine-{}", uuid::Uuid::new_v4()));
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("persisted")))
            .await
            .unwrap();
        let handle = e
            .take_thread_for_test()
            .expect("sqlite engine has a thread");
        let clone = e.clone();
        drop(e);
        std::thread::sleep(Duration::from_millis(100));
        assert!(!handle.is_finished(), "a clone is still alive");
        drop(clone);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !handle.is_finished() {
            assert!(Instant::now() < deadline, "owner thread did not stop");
            std::thread::sleep(Duration::from_millis(10));
        }
        handle.join().unwrap();
        // Data survives a reopen.
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        assert_eq!(e.snapshot().tasks.len(), 1);
        drop(e);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn stopped_owner_gives_error() {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        drop(rx);
        let e = Engine::from_parts_for_test(tx);
        assert_eq!(
            e.exec(Command::Undo).await,
            Err(crate::PrioError::Storage("engine stopped".into()))
        );
    }

    #[test]
    fn local_config_has_a_zone() {
        let _ = EngineConfig::local().tz;
    }
}
