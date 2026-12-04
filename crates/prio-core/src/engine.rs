//! The engine actor: one owner task holds the [`Store`], handles commands and
//! syncs strictly in arrival order, and publishes immutable [`Index`]
//! snapshots that readers clone without ever waiting on the owner.

use crate::error::{PrioError, Result};
use crate::index::Index;
use crate::join::{JoinCheck, JoinMode, RemoteSummary, probe_remote};
use crate::model::{ImportReport, ListKey, MoveTo, NewTask, SortMode, TaskId, TaskPatch};
use crate::store::{Store, has_data};
use crate::sync::{SyncConfig, SyncOutcome};
use chrono_tz::Tz;
use futures::channel::{mpsc, oneshot};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use taskchampion::storage::Storage;
use uuid::Uuid;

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

/// The phases of a storage wipe. The wipe must stay undoable until the
/// rebuilt store is known to be good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WipeStep {
    /// Make the stored data unreachable (move it aside, or clear it).
    Begin,
    /// The rebuild succeeded: drop anything kept for recovery.
    Commit,
    /// The rebuild failed: undo `Begin` if the storage can. Returns whether
    /// the previous data is back (storage that cannot, returns `false`).
    Rollback,
}

enum Msg {
    Exec(Command, oneshot::Sender<Result<CommandOutput>>),
    Sync(SyncConfig, oneshot::Sender<Result<SyncOutcome>>),
    SetTz(Tz, oneshot::Sender<Result<()>>),
    /// Destroys the storage and starts over. With `keep_data` the records are
    /// re-imported as new, unsynced operations.
    #[cfg(test)]
    Wipe {
        keep_data: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    /// Probes the key and counts both sides (see [`Engine::check_join`]).
    CheckJoin(SyncConfig, Option<Uuid>, oneshot::Sender<Result<JoinCheck>>),
    /// The whole join, run in the owner so no command interleaves.
    Join {
        cfg: SyncConfig,
        last: Option<Uuid>,
        mode: Option<JoinMode>,
        reply: oneshot::Sender<Result<SyncOutcome>>,
    },
    #[cfg(test)]
    LocalOps(oneshot::Sender<Result<usize>>),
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

    /// Destroys the storage and reopens it empty, keeping the time zone.
    /// With `keep_data` every record is re-imported as new unsynced
    /// operations (undo history is lost). If the wipe fails, the old store
    /// stays open and the error is returned. Always publishes on success.
    #[cfg(test)]
    pub(crate) async fn wipe(&self, keep_data: bool) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Wipe {
                keep_data,
                reply: tx,
            })
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Whether joining `cfg` needs a question. Probes the server (nothing is
    /// uploaded) and counts what is only on this device. `last_client_id` is
    /// the client id of the account the replica last synced with, if any.
    pub async fn check_join(
        &self,
        cfg: SyncConfig,
        last_client_id: Option<Uuid>,
    ) -> Result<JoinCheck> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::CheckJoin(cfg, last_client_id, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Joins the sync key and syncs, in one step that no other command can
    /// interleave with. `mode` may be `None` only when [`Engine::check_join`]
    /// would say `ask == false` (else `InvalidInput("choose how to join")`);
    /// when no question is needed it is ignored. The caller stores
    /// `last_client_id` (this key's client id) after this succeeds; the core
    /// keeps nothing. A failure leaves this device's data intact, and
    /// repeating the join converges.
    pub async fn join(
        &self,
        cfg: SyncConfig,
        last_client_id: Option<Uuid>,
        mode: Option<JoinMode>,
    ) -> Result<SyncOutcome> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Join {
                cfg,
                last: last_client_id,
                mode,
                reply: tx,
            })
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Engine over fresh in-memory storage (tests, previews).
    pub async fn open_in_memory(cfg: EngineConfig) -> Result<Engine> {
        Self::start(
            cfg.tz,
            || async { Ok(taskchampion::storage::inmemory::InMemoryStorage::new()) },
            // Memory is replaced by the factory alone.
            |_| async { Ok(false) },
        )
        .await
    }

    /// Engine over SQLite storage in `dir`, owned by a dedicated thread.
    #[cfg(feature = "native")]
    pub async fn open_sqlite(dir: std::path::PathBuf, cfg: EngineConfig) -> Result<Engine> {
        let wipe_dir = dir.clone();
        // A crash in the middle of a wipe leaves backups behind: settle them
        // before opening.
        recover_sqlite_backups(&dir);
        Self::start(
            cfg.tz,
            move || {
                let dir = dir.clone();
                async move {
                    std::fs::create_dir_all(&dir).map_err(|e| {
                        PrioError::Storage(format!("cannot create {}: {e}", dir.display()))
                    })?;
                    Ok(taskchampion::SqliteStorage::new(
                        dir,
                        taskchampion::storage::AccessMode::ReadWrite,
                        true,
                    )
                    .await?)
                }
            },
            move |step| sqlite_wipe(wipe_dir.clone(), step),
        )
        .await
    }

    /// Engine over IndexedDB storage, owned by a local task.
    #[cfg(target_arch = "wasm32")]
    pub async fn open_indexeddb(db_name: &str, cfg: EngineConfig) -> Result<Engine> {
        let name = db_name.to_string();
        let wipe_name = name.clone();
        Self::start(
            cfg.tz,
            move || {
                let name = name.clone();
                async move { Ok(taskchampion::IndexedDbStorage::new(name).await?) }
            },
            move |step| {
                let name = wipe_name.clone();
                async move {
                    // Cleared stores cannot be put back; the owner re-imports.
                    match step {
                        WipeStep::Begin => clear_indexeddb(&name).await.map(|()| false),
                        _ => Ok(false),
                    }
                }
            },
        )
        .await
    }

    /// Spawns the owner, which creates the storage and store itself (they
    /// need not be `Send`), and waits until opening succeeded or failed.
    ///
    /// `make` opens the storage and may be called again after a wipe; `wipe`
    /// destroys the stored data while no store is open on it (it does nothing
    /// for storage that `make` creates empty each time).
    async fn start<S, F, Fut, W, WFut>(tz: Tz, make: F, wipe: W) -> Result<Engine>
    where
        S: Storage + 'static,
        F: Fn() -> Fut + MaybeSend + 'static,
        Fut: Future<Output = Result<S>> + 'static,
        W: Fn(WipeStep) -> WFut + MaybeSend + 'static,
        WFut: Future<Output = Result<bool>> + 'static,
    {
        let (tx, rx) = mpsc::unbounded();
        let (ready_tx, ready_rx) = oneshot::channel::<Result<Arc<Shared>>>();
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(run_owner(make, wipe, tz, rx, ready_tx));
        #[cfg(not(target_arch = "wasm32"))]
        let thread = spawn_thread(move || run_owner(make, wipe, tz, rx, ready_tx))?;
        let shared = ready_rx.await.map_err(|_| stopped())??;
        #[cfg(all(test, feature = "native"))]
        {
            *shared.thread.lock().unwrap() = Some(thread);
        }
        #[cfg(all(not(test), not(target_arch = "wasm32")))]
        drop(thread);
        Ok(Engine { tx, shared })
    }

    /// Unsynced local operations in the store.
    #[cfg(test)]
    async fn local_operations_for_test(&self) -> usize {
        let (tx, rx) = oneshot::channel();
        self.tx.unbounded_send(Msg::LocalOps(tx)).unwrap();
        rx.await.unwrap().unwrap()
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
async fn run_owner<S, F, Fut, W, WFut>(
    make: F,
    wipe: W,
    tz: Tz,
    rx: mpsc::UnboundedReceiver<Msg>,
    ready_tx: oneshot::Sender<Result<Arc<Shared>>>,
) where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    let store = match make().await {
        Ok(storage) => Store::open(storage, tz).await,
        Err(e) => Err(e),
    };
    match store {
        Ok(store) => {
            let shared = Arc::new(Shared::new(store.index_arc()));
            let _ = ready_tx.send(Ok(shared.clone()));
            owner_loop(store, rx, shared, &make, &wipe).await;
        }
        Err(e) => {
            let _ = ready_tx.send(Err(e));
        }
    }
}

/// Handles messages in arrival order until every `Engine` handle is gone.
async fn owner_loop<S, F, Fut, W, WFut>(
    mut store: Store<S>,
    mut rx: mpsc::UnboundedReceiver<Msg>,
    shared: Arc<Shared>,
    make: &F,
    wipe: &W,
) where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    use futures::StreamExt;
    // Publish only when the index really differs from the last published one,
    // so a no-op command costs subscribers nothing. `force` publishes anyway.
    let mut published = store.index_arc();
    let mut publish = |store: &Store<S>, force: bool| {
        let now = store.index_arc();
        if force || (!Arc::ptr_eq(&now, &published) && *now != *published) {
            published = now.clone();
            shared.publish(now);
        }
    };
    while let Some(msg) = rx.next().await {
        match msg {
            Msg::Exec(cmd, reply) => {
                let out = run_command(&mut store, cmd).await;
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::Sync(cfg, reply) => {
                let out = store.sync(&cfg).await;
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::SetTz(tz, reply) => {
                let out = store.set_tz(tz).await;
                publish(&store, false);
                let _ = reply.send(out);
            }
            #[cfg(test)]
            Msg::LocalOps(reply) => {
                let _ = reply.send(store.num_local_operations().await);
            }
            Msg::CheckJoin(cfg, last, reply) => {
                let _ = reply.send(check_join(&mut store, &cfg, last).await);
            }
            Msg::Join {
                cfg,
                last,
                mode,
                reply,
            } => {
                let (reopened, out) = join_store(store, &cfg, last, mode, make, wipe).await;
                match reopened {
                    Some(s) => store = s,
                    None => {
                        let _ = reply.send(out);
                        return;
                    }
                }
                publish(&store, false);
                let _ = reply.send(out);
            }
            #[cfg(test)]
            Msg::Wipe { keep_data, reply } => {
                let (reopened, out) = wipe_store(store, keep_data, make, wipe).await;
                match reopened {
                    Some(s) => store = s,
                    None => {
                        // No store could be reopened: stop, so callers see
                        // "engine stopped" rather than a half-working engine.
                        let _ = reply.send(out);
                        return;
                    }
                }
                publish(&store, out.is_ok());
                let _ = reply.send(out);
            }
        }
    }
}

async fn check_join<S: Storage>(
    store: &mut Store<S>,
    cfg: &SyncConfig,
    last: Option<Uuid>,
) -> Result<JoinCheck> {
    let remote = probe_remote(cfg).await?;
    let (own_has, local_tasks) = store.own_summary(&remote.record_uuids).await?;
    let same_account = last == Some(cfg.client_id);
    Ok(JoinCheck {
        ask: !same_account && remote.has_data && own_has,
        same_account,
        remote_tasks: remote.tasks,
        local_tasks,
    })
}

/// The join (design 5.3). Probes again, so a retry works from the server's
/// current state. Returns the store to keep using (`None`: nothing could be
/// reopened after a failed wipe).
async fn join_store<S, F, Fut, W, WFut>(
    mut store: Store<S>,
    cfg: &SyncConfig,
    last: Option<Uuid>,
    mode: Option<JoinMode>,
    make: &F,
    wipe: &W,
) -> (Option<Store<S>>, Result<SyncOutcome>)
where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    let before = store.index_arc();
    // Same account: the replica already belongs to it, so this is a sync.
    if last == Some(cfg.client_id) {
        let out = store.sync(cfg).await;
        return (Some(store), out);
    }
    let remote: RemoteSummary = match probe_remote(cfg).await {
        Ok(r) => r,
        Err(e) => return (Some(store), Err(e)),
    };
    let own_has = match store.own_records(&remote.record_uuids).await {
        Ok(own) => has_data(&own),
        Err(e) => return (Some(store), Err(e)),
    };
    // The question is only asked when both sides have data; otherwise there
    // is nothing to choose and `mode` is ignored.
    let mode = if remote.has_data && own_has {
        match mode {
            Some(m) => Some(m),
            None => {
                return (
                    Some(store),
                    Err(PrioError::InvalidInput("choose how to join".into())),
                );
            }
        }
    } else {
        None
    };
    // A replica that synced with another account carries no pending
    // operations and the other account's base version: rebuild it so
    // everything uploads. Keep-remote (or nothing of its own) discards it.
    let wipe_keeps_data = match mode {
        Some(JoinMode::KeepRemote) => Some(false),
        _ if last.is_some() => Some(own_has),
        _ => None,
    };
    if let Some(keep) = wipe_keeps_data {
        let (reopened, out) = wipe_store(store, keep, make, wipe).await;
        store = match reopened {
            Some(s) => s,
            None => return (None, out.map(|()| SyncOutcome { changed: true })),
        };
        if let Err(e) = out {
            return (Some(store), Err(e));
        }
    }
    let mut keep_local_meta = None;
    let fixed = match mode {
        Some(JoinMode::Merge) => store.merge_fixup(&remote).await,
        Some(JoinMode::KeepLocal) => {
            keep_local_meta = Some(store.index().meta.clone());
            Ok(())
        }
        // Write the account's meta first so its fresh timestamps beat this
        // device's defaults. (An empty server has none: this device's meta
        // uploads.)
        Some(JoinMode::KeepRemote) | None => match &remote.meta {
            Some(meta) => store.write_meta(meta).await,
            None => Ok(()),
        },
    };
    if let Err(e) = fixed {
        return (Some(store), Err(e));
    }
    let mut synced = store.sync(cfg).await.map(|_| ());
    if let (Ok(()), Some(meta)) = (&synced, &keep_local_meta) {
        // Keep-local's second round (see `keep_local_delete`).
        synced = async {
            store.keep_local_delete(&remote, meta).await?;
            store.sync(cfg).await.map(|_| ())
        }
        .await;
    }
    let out = synced.map(|()| SyncOutcome {
        changed: *store.index_arc() != *before,
    });
    (Some(store), out)
}

/// Exports (if asked), drops the store, wipes the storage, reopens it empty
/// and re-imports. On failure the old data is reopened (the export is kept in
/// memory only) and the error returned; `None` means nothing could be
/// reopened.
async fn wipe_store<S, F, Fut, W, WFut>(
    mut store: Store<S>,
    keep_data: bool,
    make: &F,
    wipe: &W,
) -> (Option<Store<S>>, Result<()>)
where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    let tz = store.tz();
    let records = if keep_data {
        match store.export_all().await {
            Ok(r) => r,
            Err(e) => return (Some(store), Err(e)),
        }
    } else {
        Vec::new()
    };
    // An open SQLite handle would block moving its file, so close the store
    // first.
    drop(store);

    let rebuilt: Result<Store<S>> = async {
        wipe(WipeStep::Begin).await?;
        let mut fresh = Store::open(make().await?, tz).await?;
        if keep_data {
            // Cloned: the export must survive a failed import.
            fresh.import_as_new(records.clone()).await?;
        }
        // The commit point. If it fails the wipe failed: `fresh` is dropped
        // on the way out and the rollback below runs.
        wipe(WipeStep::Commit).await?;
        Ok(fresh)
    }
    .await;
    match rebuilt {
        Ok(fresh) => (Some(fresh), Ok(())),
        Err(e) => {
            // The failed rebuild's store is gone (dropped above). Put the
            // previous data back: storage that keeps it aside restores it
            // itself; otherwise re-import the export into whatever opens.
            let by_storage = wipe(WipeStep::Rollback).await.unwrap_or(false);
            let back = match make().await {
                Ok(storage) => Store::open(storage, tz).await.ok(),
                Err(_) => None,
            };
            let (back, restored) = match back {
                Some(mut s) if !by_storage && keep_data => {
                    let ok = s.import_as_new(records).await.is_ok();
                    (Some(s), ok)
                }
                Some(s) => (Some(s), by_storage),
                None => (None, false),
            };
            let note = if restored {
                "; previous data restored"
            } else if keep_data || by_storage {
                "; previous data could NOT be restored"
            } else {
                ""
            };
            (
                back,
                Err(PrioError::Storage(format!("wipe failed: {e}{note}"))),
            )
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

#[cfg(feature = "native")]
const SQLITE_FILES: [&str; 4] = [
    "taskchampion.sqlite3",
    "taskchampion.sqlite3-wal",
    "taskchampion.sqlite3-shm",
    "taskchampion.sqlite3-journal",
];
#[cfg(feature = "native")]
const BACKUP_SUFFIX: &str = ".prio-wipe-bak";

/// Runs `op`, retrying briefly: a dropped store's connection may close a
/// moment later, and Windows refuses to move or delete an open file.
#[cfg(feature = "native")]
async fn fs_retry(op: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut attempts = 0;
    loop {
        match op() {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if attempts >= 40 => return Err(e),
            Err(_) => {
                attempts += 1;
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        }
    }
}

/// Exists while a wipe is in progress and not yet committed. Its removal is
/// the commit point: with the marker present the backups are the original data,
/// without it any `*.prio-wipe-bak` is stale and must never be restored.
#[cfg(feature = "native")]
const WIPE_MARKER: &str = "taskchampion.prio-wipe-pending";

/// Moves the backups back over whatever is there. Order matters for crashes
/// part-way through `Begin`, which renames the auxiliary files first and the
/// main database last:
/// - main backup present: every original file was moved aside, so all files
///   not backed up are new and are discarded, and every backup is restored;
/// - main backup absent: the main database was never moved and is still the
///   original; only the auxiliary backups that exist are put back.
#[cfg(feature = "native")]
fn restore_sqlite_backups(dir: &std::path::Path) -> std::io::Result<()> {
    let backup = |name: &str| dir.join(format!("{name}{BACKUP_SUFFIX}"));
    let remove = |path: &std::path::Path| match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    let all_moved = backup(SQLITE_FILES[0]).exists();
    // Auxiliary files first, main database last.
    for name in SQLITE_FILES.into_iter().rev() {
        let (path, bak) = (dir.join(name), backup(name));
        if bak.exists() {
            remove(&path)?;
            std::fs::rename(&bak, &path)?;
        } else if all_moved {
            remove(&path)?;
        }
    }
    Ok(())
}

/// The SQLite wipe. `Begin` writes the marker, then moves the database and
/// its journal files aside (`*.prio-wipe-bak`, auxiliary files first, the
/// main database last) rather than deleting them. `Commit` removes the marker
/// (the commit point; if that fails the wipe has failed) and then the backups
/// best-effort. `Rollback` restores the backups and removes the marker last.
#[cfg(feature = "native")]
async fn sqlite_wipe(dir: std::path::PathBuf, step: WipeStep) -> Result<bool> {
    let io = |what: &str, path: &std::path::Path, e: std::io::Error| {
        PrioError::Storage(format!("cannot {what} {}: {e}", path.display()))
    };
    let bak = |name: &str| dir.join(format!("{name}{BACKUP_SUFFIX}"));
    let marker = dir.join(WIPE_MARKER);
    match step {
        WipeStep::Begin => {
            // A marker means an earlier wipe has not settled: its backups are
            // the real data, so touch nothing.
            if marker.exists() {
                return Err(PrioError::Storage(format!(
                    "a previous wipe is unfinished ({} exists)",
                    marker.display()
                )));
            }
            // Nothing older than this wipe may be mistaken for its backups.
            for name in SQLITE_FILES {
                let backup = bak(name);
                fs_retry(|| std::fs::remove_file(&backup))
                    .await
                    .map_err(|e| io("remove", &backup, e))?;
            }
            let file = std::fs::File::create(&marker).map_err(|e| io("create", &marker, e))?;
            file.sync_all().map_err(|e| io("sync", &marker, e))?;
            drop(file);
            // On failure the owner calls `Rollback`, which moves back
            // whatever was already set aside.
            for name in SQLITE_FILES.into_iter().rev() {
                let path = dir.join(name);
                if path.exists() {
                    let backup = bak(name);
                    fs_retry(|| std::fs::rename(&path, &backup))
                        .await
                        .map_err(|e| io("move aside", &path, e))?;
                }
            }
            Ok(false)
        }
        WipeStep::Commit => {
            fs_retry(|| std::fs::remove_file(&marker))
                .await
                .map_err(|e| io("commit (remove marker)", &marker, e))?;
            // Auxiliary backups first, the main one last: a leftover main
            // backup is the one that is still correct to restore.
            for name in SQLITE_FILES.into_iter().rev() {
                let backup = bak(name);
                if let Err(e) = fs_retry(|| std::fs::remove_file(&backup)).await {
                    // Harmless: without the marker it is deleted at next open.
                    eprintln!("prio: cannot remove {}: {e}", backup.display());
                }
            }
            Ok(false)
        }
        WipeStep::Rollback => {
            // The store using the new files is already dropped; Windows may
            // still hold them for a moment, so retry.
            let mut attempts = 0;
            while let Err(e) = restore_sqlite_backups(&dir) {
                attempts += 1;
                if attempts > 40 {
                    return Err(io("restore backups in", &dir, e));
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            fs_retry(|| std::fs::remove_file(&marker))
                .await
                .map_err(|e| io("remove", &marker, e))?;
            Ok(true)
        }
    }
}

/// Settles what a crash during a wipe left behind. With the marker present
/// the wipe never committed, so the backups are the data: they are restored
/// and the marker removed. Without it, any backup is stale (a commit that
/// could not delete it) and is deleted, never restored.
#[cfg(feature = "native")]
fn recover_sqlite_backups(dir: &std::path::Path) {
    let marker = dir.join(WIPE_MARKER);
    if marker.exists() {
        match restore_sqlite_backups(dir) {
            Ok(()) => {
                let _ = std::fs::remove_file(&marker);
            }
            // Keep the marker so the next start tries again.
            Err(e) => eprintln!(
                "prio: cannot restore wipe backups in {}: {e}",
                dir.display()
            ),
        }
        return;
    }
    for name in SQLITE_FILES {
        let bak = dir.join(format!("{name}{BACKUP_SUFFIX}"));
        if bak.exists() {
            eprintln!("prio: removing stale wipe backup {}", bak.display());
            let _ = std::fs::remove_file(&bak);
        }
    }
}

/// Empties every object store of the IndexedDB database `name`.
///
/// The database itself is not deleted: TaskChampion's storage never closes
/// its connection when dropped (it is only released by garbage collection), so
/// `deleteDatabase` would stay blocked on our own old connection. Clearing the
/// stores works while other connections are open and leaves the same schema
/// behind, which `IndexedDbStorage::new` reopens as an empty database.
#[cfg(target_arch = "wasm32")]
async fn clear_indexeddb(name: &str) -> Result<()> {
    let fail = |e: idb::Error| PrioError::Storage(format!("cannot wipe IndexedDB {name}: {e}"));
    let db = idb::Factory::new()
        .map_err(fail)?
        .open(name, None)
        .map_err(fail)?
        .await
        .map_err(fail)?;
    let wiped = async {
        let stores = db.store_names();
        if stores.is_empty() {
            return Ok(());
        }
        let tx = db.transaction(&stores, idb::TransactionMode::ReadWrite)?;
        for store in &stores {
            tx.object_store(store)?.clear()?;
        }
        tx.await?;
        Ok(())
    }
    .await;
    db.close();
    wiped.map_err(fail)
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
    async fn wipe_empties_store() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("x"))).await.unwrap();
        e.exec(Command::CreateList { name: "L".into() })
            .await
            .unwrap();
        let tz: Tz = "Pacific/Kiritimati".parse().unwrap();
        e.set_tz(tz).await.unwrap();
        let before = e.revision();
        e.wipe(false).await.unwrap();
        let snap = e.snapshot();
        assert!(snap.tasks.is_empty() && snap.lists.is_empty());
        assert_eq!(snap.meta, crate::MetaRecord::default());
        assert_eq!(snap.tz, tz, "the zone survives a wipe");
        assert_eq!(e.revision(), before + 1);
        // An already empty store still publishes.
        e.wipe(false).await.unwrap();
        assert_eq!(e.revision(), before + 2);
        // Still usable.
        e.exec(Command::AddTask(new_task("again"))).await.unwrap();
        assert_eq!(e.snapshot().tasks.len(), 1);
    }

    #[tokio::test]
    async fn wipe_keep_data_rebuilds_unsynced() {
        use crate::sync::SyncKey;
        let Some(url) = crate::test_support::sync_url() else {
            return;
        };
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let CommandOutput::Task(a) = e.exec(Command::AddTask(new_task("a"))).await.unwrap() else {
            panic!()
        };
        let CommandOutput::Task(b) = e.exec(Command::AddTask(new_task("b"))).await.unwrap() else {
            panic!()
        };
        e.exec(Command::CreateList {
            name: "Work".into(),
        })
        .await
        .unwrap();
        e.sync(SyncKey::generate(&url).config(false)).await.unwrap();
        let before = e.snapshot();
        let rev = e.revision();
        e.wipe(true).await.unwrap();
        let after = e.snapshot();
        assert_eq!(after.tasks, before.tasks);
        assert_eq!(after.lists, before.lists);
        assert!(after.tasks.contains_key(&a) && after.tasks.contains_key(&b));
        assert_eq!(e.revision(), rev + 1);
        // Everything is unsynced again (the base version is NIL: the wipe
        // started from empty storage, and the upload below to a fresh
        // account only succeeds from a NIL parent).
        assert!(e.local_operations_for_test().await > 0);
        // So a different account gets it all.
        let other = SyncKey::generate(&url).config(false);
        let probe = crate::join::probe_remote(&other).await.unwrap();
        assert!(!probe.has_data);
        e.sync(other.clone()).await.unwrap();
        let probe = crate::join::probe_remote(&other).await.unwrap();
        assert_eq!(probe.tasks, 2);
        assert_eq!(probe.lists, 1);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn wipe_sqlite_deletes_file() {
        let dir = std::env::temp_dir().join(format!("prio-wipe-{}", uuid::Uuid::new_v4()));
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("x"))).await.unwrap();
        let file = dir.join("taskchampion.sqlite3");
        assert!(file.exists());
        e.wipe(false).await.unwrap();
        assert!(e.snapshot().tasks.is_empty());
        // A fresh database was created in its place.
        assert!(file.exists());
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(BACKUP_SUFFIX))
            .collect();
        assert!(leftovers.is_empty(), "backups removed: {leftovers:?}");
        // And it persists: reopen sees no tasks, new work is stored.
        e.exec(Command::AddTask(new_task("y"))).await.unwrap();
        let h = e.take_thread_for_test().unwrap();
        drop(e);
        h.join().unwrap();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        let titles: Vec<_> = e
            .snapshot()
            .tasks
            .values()
            .map(|t| t.title.clone())
            .collect();
        assert_eq!(titles, vec!["y".to_string()]);
        drop(e);
        std::fs::remove_dir_all(dir).ok();
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn failed_wipe_keeps_the_old_store() {
        use std::sync::atomic::AtomicBool;
        let fail = Arc::new(AtomicBool::new(true));
        // A file-backed engine whose wipe fails: the data must survive.
        let dir = std::env::temp_dir().join(format!("prio-wipefail-{}", uuid::Uuid::new_v4()));
        let d2 = dir.clone();
        let f2 = fail.clone();
        let e = Engine::start(
            chrono_tz::UTC,
            move || {
                let dir = d2.clone();
                async move {
                    std::fs::create_dir_all(&dir).unwrap();
                    Ok(taskchampion::SqliteStorage::new(
                        dir,
                        taskchampion::storage::AccessMode::ReadWrite,
                        true,
                    )
                    .await?)
                }
            },
            move |step| {
                let f = f2.clone();
                async move {
                    match step {
                        WipeStep::Begin if f.load(Ordering::SeqCst) => {
                            Err(PrioError::Storage("nope".into()))
                        }
                        // Nothing was touched, so the storage is as it was.
                        WipeStep::Rollback => Ok(true),
                        _ => Ok(false),
                    }
                }
            },
        )
        .await
        .unwrap();
        e.exec(Command::AddTask(new_task("keep"))).await.unwrap();
        let Err(PrioError::Storage(m)) = e.wipe(true).await else {
            panic!("the wipe must fail")
        };
        assert!(
            m.contains("nope") && m.contains("previous data restored"),
            "{m}"
        );
        assert_eq!(e.snapshot().tasks.len(), 1);
        e.exec(Command::AddTask(new_task("more"))).await.unwrap();
        assert_eq!(e.snapshot().tasks.len(), 2);
        drop(e);
        std::fs::remove_dir_all(dir).ok();
    }

    /// A store factory that fails on the listed (1-based) calls.
    #[cfg(feature = "native")]
    fn failing_sqlite_make(
        dir: std::path::PathBuf,
        fail_on: &'static [usize],
    ) -> impl Fn() -> std::pin::Pin<Box<dyn Future<Output = Result<taskchampion::SqliteStorage>>>>
    + Send
    + 'static {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        move || {
            let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
            let dir = dir.clone();
            Box::pin(async move {
                if fail_on.contains(&n) {
                    return Err(PrioError::Storage("injected open failure".into()));
                }
                Ok(taskchampion::SqliteStorage::new(
                    dir,
                    taskchampion::storage::AccessMode::ReadWrite,
                    true,
                )
                .await?)
            })
        }
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn sqlite_wipe_failing_after_the_destroy_step_keeps_the_data() {
        for keep_data in [true, false] {
            let dir = std::env::temp_dir().join(format!("prio-wipe2-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let d = dir.clone();
            // Call 1 opens; call 2 (the rebuild) fails; call 3 reopens.
            let e = Engine::start(
                chrono_tz::UTC,
                failing_sqlite_make(dir.clone(), &[2]),
                move |step| sqlite_wipe(d.clone(), step),
            )
            .await
            .unwrap();
            e.exec(Command::AddTask(new_task("precious")))
                .await
                .unwrap();
            let rev = e.revision();
            let Err(PrioError::Storage(m)) = e.wipe(keep_data).await else {
                panic!("the wipe must fail")
            };
            assert!(
                m.contains("injected") && m.contains("previous data restored"),
                "{m}"
            );
            assert_eq!(e.snapshot().tasks.len(), 1, "keep_data={keep_data}");
            assert_eq!(e.revision(), rev, "a failed wipe does not publish");
            // The engine still works and nothing is left behind.
            e.exec(Command::AddTask(new_task("more"))).await.unwrap();
            assert_eq!(e.snapshot().tasks.len(), 2);
            let h = e.take_thread_for_test().unwrap();
            drop(e);
            h.join().unwrap();
            let names: Vec<_> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                !names.iter().any(|n| n.ends_with(BACKUP_SUFFIX)),
                "{names:?}"
            );
            std::fs::remove_dir_all(dir).ok();
        }
    }

    #[cfg(feature = "native")]
    async fn close_engine(e: Engine) {
        let h = e.take_thread_for_test().unwrap();
        drop(e);
        h.join().unwrap();
    }

    #[cfg(feature = "native")]
    fn titles_of(e: &Engine) -> Vec<String> {
        let mut t: Vec<_> = e
            .snapshot()
            .tasks
            .values()
            .map(|t| t.title.clone())
            .collect();
        t.sort();
        t
    }

    #[cfg(feature = "native")]
    fn wipe_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("prio-wipe3-{}", uuid::Uuid::new_v4()))
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn sqlite_stale_backup_after_a_committed_wipe_is_never_restored() {
        let dir = wipe_dir();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("old"))).await.unwrap();
        e.wipe(false).await.unwrap();
        e.exec(Command::AddTask(new_task("after"))).await.unwrap();
        assert!(!dir.join(WIPE_MARKER).exists(), "commit removed the marker");
        close_engine(e).await;
        // A backup the commit could not delete (e.g. held by a scanner).
        for name in SQLITE_FILES {
            std::fs::write(dir.join(format!("{name}{BACKUP_SUFFIX}")), b"stale").unwrap();
        }
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        assert_eq!(titles_of(&e), vec!["after".to_string()]);
        assert!(
            !dir.join(format!("taskchampion.sqlite3{BACKUP_SUFFIX}"))
                .exists()
        );
        close_engine(e).await;
        std::fs::remove_dir_all(dir).ok();
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn sqlite_crash_mid_rebuild_restores_the_original() {
        let dir = wipe_dir();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("kept"))).await.unwrap();
        close_engine(e).await;
        let main = dir.join("taskchampion.sqlite3");
        let bak = dir.join(format!("taskchampion.sqlite3{BACKUP_SUFFIX}"));
        let marker = dir.join(WIPE_MARKER);

        // Crash right after the database was moved aside.
        std::fs::write(&marker, b"").unwrap();
        std::fs::rename(&main, &bak).unwrap();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        assert_eq!(titles_of(&e), vec!["kept".to_string()]);
        assert!(!bak.exists() && !marker.exists());
        close_engine(e).await;

        // Crash mid-rebuild: a new, partly imported database and the backup.
        let original = dir.join("original.copy");
        std::fs::copy(&main, &original).unwrap();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("half-imported")))
            .await
            .unwrap();
        close_engine(e).await;
        std::fs::write(&marker, b"").unwrap();
        std::fs::rename(&original, &bak).unwrap();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        assert_eq!(titles_of(&e), vec!["kept".to_string()]);
        assert!(!bak.exists() && !marker.exists() && main.exists());
        close_engine(e).await;
        std::fs::remove_dir_all(dir).ok();
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn sqlite_crash_mid_begin_puts_back_what_was_moved() {
        let dir = wipe_dir();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("kept"))).await.unwrap();
        close_engine(e).await;
        // Begin moves auxiliary files first and the main database last, so a
        // crash in between leaves the marker, an auxiliary backup and the
        // untouched main database.
        let wal_bak = dir.join(format!("taskchampion.sqlite3-wal{BACKUP_SUFFIX}"));
        std::fs::write(&wal_bak, b"").unwrap();
        let marker = dir.join(WIPE_MARKER);
        std::fs::write(&marker, b"").unwrap();
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        assert_eq!(titles_of(&e), vec!["kept".to_string()]);
        assert!(!wal_bak.exists() && !marker.exists());
        close_engine(e).await;
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn in_memory_wipe_failing_after_the_destroy_step_reimports() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = calls.clone();
        // Call 1 opens; call 2 (the rebuild) fails; call 3 reopens (empty).
        let e = Engine::start(
            chrono_tz::UTC,
            move || {
                let n = c.fetch_add(1, Ordering::SeqCst) + 1;
                async move {
                    if n == 2 {
                        Err(PrioError::Storage("injected open failure".into()))
                    } else {
                        Ok(taskchampion::storage::inmemory::InMemoryStorage::new())
                    }
                }
            },
            |_| async { Ok(false) },
        )
        .await
        .unwrap();
        e.exec(Command::AddTask(new_task("precious")))
            .await
            .unwrap();
        let before = e.snapshot();
        let Err(PrioError::Storage(m)) = e.wipe(true).await else {
            panic!("the wipe must fail")
        };
        assert!(m.contains("previous data restored"), "{m}");
        assert_eq!(e.snapshot().tasks, before.tasks);
        // Without keep_data there is nothing to restore, and it says so by saying nothing.
        calls.store(1, Ordering::SeqCst);
        let Err(PrioError::Storage(m)) = e.wipe(false).await else {
            panic!("the wipe must fail")
        };
        assert!(!m.contains("restored"), "{m}");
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

#[cfg(all(test, target_arch = "wasm32"))]
mod wasm_tests {
    use super::*;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    async fn wipe_indexeddb_deletes_and_recreates() {
        let name = format!("prio-wipe-{}", uuid::Uuid::new_v4());
        let cfg = || EngineConfig { tz: chrono_tz::UTC };
        let task = |t: &str| {
            Command::AddTask(NewTask {
                list: crate::ListKey::MyTasks,
                parent: None,
                title: t.into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
            })
        };
        let e = Engine::open_indexeddb(&name, cfg()).await.unwrap();
        e.exec(task("a")).await.unwrap();
        e.exec(task("b")).await.unwrap();
        e.wipe(true).await.unwrap();
        assert_eq!(e.snapshot().tasks.len(), 2, "keep_data rebuilds");
        e.wipe(false).await.unwrap();
        assert!(e.snapshot().tasks.is_empty());
        e.exec(task("c")).await.unwrap();
        drop(e);
        let e = Engine::open_indexeddb(&name, cfg()).await.unwrap();
        let titles: Vec<_> = e
            .snapshot()
            .tasks
            .values()
            .map(|t| t.title.clone())
            .collect();
        assert_eq!(titles, vec!["c".to_string()]);
    }
}
