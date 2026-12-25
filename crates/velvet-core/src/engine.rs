//! The engine actor: one owner task holds the [`Store`], handles commands and
//! syncs strictly in arrival order, and publishes immutable [`Index`]
//! snapshots that readers clone without ever waiting on the owner.

use crate::error::{Result, VelvetError};
use crate::index::Index;
use crate::join::{JoinCheck, JoinMode, RemoteSummary};
use crate::model::{
    ImportReport, ListKey, MetaRecord, MoveTo, NewTask, SortMode, TaskId, TaskPatch,
};
use crate::store::journal::Slot as Journal;
use crate::store::{Store, has_data};
use crate::sync::{SyncConfig, SyncOutcome};
use crate::tw_json::TwImportPreview;
use chrono::{DateTime, Utc};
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
    CreateList {
        name: String,
    },
    RenameList {
        list: ListKey,
        name: String,
    },
    DeleteList {
        list: ListKey,
    },
    MoveList {
        list: ListKey,
        to_index: usize,
    },
    SetListSort {
        list: ListKey,
        sort: SortMode,
    },
    /// Renames a tag on every open and completed task: `Count` says how many.
    /// If the new name is a tag already, this is `DuplicateTagName` unless
    /// `merge` is set.
    RenameTag {
        tag: String,
        name: String,
        merge: bool,
    },
    /// Removes a tag from every open and completed task: `Count` says how many.
    DeleteTag {
        tag: String,
    },
    /// Not `MyOrder`: there is no order across lists.
    SetStarredSort {
        sort: SortMode,
    },
    AddTask(NewTask),
    UpdateTask {
        id: TaskId,
        patch: TaskPatch,
    },
    MoveTask {
        id: TaskId,
        to: MoveTo,
    },
    Complete {
        id: TaskId,
    },
    /// [`Command::Complete`] from a reminder, which names the occurrence it was
    /// for: nothing happens once the task has moved on from that day.
    CompleteReminded {
        id: TaskId,
        fire_at: DateTime<Utc>,
    },
    Uncomplete {
        id: TaskId,
    },
    DeleteTask {
        id: TaskId,
    },
    DeleteCompleted {
        list: ListKey,
    },
    Undo,
    ImportGoogle {
        json: String,
    },
    ExportJson,
    /// Every live task in `task export` format.
    ExportTaskwarrior,
    /// What importing this Taskwarrior export would add.
    PreviewTaskwarriorImport {
        json: String,
    },
    ImportTaskwarrior {
        json: String,
    },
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
    TwPreview(TwImportPreview),
}

/// The [`VelvetError::InvalidInput`] message of a join that needs a mode:
/// both sides have data and none was given ([`Engine::check_join`] says
/// `ask`).
pub const CHOOSE_JOIN: &str = "choose how to join";

/// Whether `e` is the [`CHOOSE_JOIN`] refusal.
pub fn is_choose_join(e: &VelvetError) -> bool {
    matches!(e, VelvetError::InvalidInput(m) if m == CHOOSE_JOIN)
}

/// What [`Engine::rejoin`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RejoinOutcome {
    /// The tasks shown on this device changed.
    pub changed: bool,
    /// Records (tasks, lists, My Tasks) that got at least one of this
    /// device's edits: "N changes from this device were added after the key
    /// change."
    ///
    /// Counted against the server as it is now: a retry after a rejoin that
    /// failed only after its push (the edits already reached the server)
    /// finds them there and may report fewer, down to 0.
    pub applied: usize,
    /// Records with an edit of this device that wasn't added, so it is lost:
    /// the account's version is newer, or it no longer has the record.
    pub left_out: usize,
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
    /// An add with the caller's id (see [`Engine::add_task_as`]).
    AddAs(TaskId, NewTask, oneshot::Sender<Result<TaskId>>),
    /// With `true`, of the account last synced with ([`Engine::sync_own`]).
    Sync(SyncConfig, bool, oneshot::Sender<Result<SyncOutcome>>),
    SetTz(Tz, oneshot::Sender<Result<()>>),
    /// Destroys the storage and starts over. With `keep_data` the records are
    /// re-imported as new, unsynced operations; without, the pending upload
    /// marker is dropped too ([`Engine::clear`]).
    Wipe {
        keep_data: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    /// Rebuild, then sync (see [`Engine::upload_to_server`]).
    Upload(SyncConfig, oneshot::Sender<Result<SyncOutcome>>),
    /// The pending upload's server (see [`Engine::pending_upload`]).
    PendingUpload(oneshot::Sender<Result<Option<String>>>),
    /// Probes the key and counts both sides (see [`Engine::check_join`]).
    CheckJoin(SyncConfig, Option<Uuid>, oneshot::Sender<Result<JoinCheck>>),
    /// The whole join, run in the owner so no command interleaves.
    Join {
        cfg: SyncConfig,
        last: Option<Uuid>,
        mode: Option<JoinMode>,
        /// Test hook: fail with an error at the named step (always `None`
        /// outside tests).
        fail: Option<&'static str>,
        reply: oneshot::Sender<Result<SyncOutcome>>,
    },
    /// [`Engine::rejoin`].
    Rejoin {
        cfg: SyncConfig,
        /// Test hook, as for `Join`.
        fail: Option<&'static str>,
        reply: oneshot::Sender<Result<RejoinOutcome>>,
    },
    /// [`Engine::knows_account`].
    Knows(Uuid, oneshot::Sender<Result<bool>>),
    /// [`Engine::upload_copy`].
    UploadCopy(SyncConfig, Vec<Uuid>, bool, oneshot::Sender<Result<()>>),
    /// [`Engine::finish_reading`].
    #[cfg(feature = "native")]
    FinishReading(std::time::Duration, oneshot::Sender<()>),
    #[cfg(all(test, feature = "native"))]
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

fn stopped() -> VelvetError {
    VelvetError::Storage("engine stopped".into())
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

    /// [`Command::AddTask`] with the caller's id: repeating it adds nothing.
    pub async fn add_task_as(&self, id: TaskId, t: NewTask) -> Result<TaskId> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::AddAs(id, t, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Refuses a server that doesn't know what this device last synced
    /// (`HistoryMismatch`, or `UnknownAccount` when the account has nothing).
    pub async fn sync(&self, cfg: SyncConfig) -> Result<SyncOutcome> {
        self.sync_as(cfg, false).await
    }

    /// Syncs with the account this device last synced with: the caller has
    /// checked that the client id is the same. If its server lost tasks or
    /// changes (it was restored from a backup, or emptied), nothing is asked:
    /// this device puts back what it has, and later changes win
    /// ([`SyncOutcome::put_back`]).
    pub async fn sync_own(&self, cfg: SyncConfig) -> Result<SyncOutcome> {
        self.sync_as(cfg, true).await
    }

    /// [`Store::upload_copy`], for a new key ([`crate::rotation`]).
    pub(crate) async fn upload_copy(
        &self,
        cfg: SyncConfig,
        before: Vec<Uuid>,
        restored: bool,
    ) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::UploadCopy(cfg, before, restored, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Whether this device's tasks are `client_id`'s, now or before the
    /// account's key was replaced. A server that has the account under an
    /// earlier one was restored from a backup: see
    /// [`crate::rotation::put_back`].
    pub async fn knows_account(&self, client_id: Uuid) -> Result<bool> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Knows(client_id, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// After a sync the engine reads the versions its journal lacks
    /// ([`Store::read_earlier`]) whenever it has nothing else to do. A process
    /// that is about to end gives it up to `limit` for that.
    #[cfg(feature = "native")]
    pub async fn finish_reading(&self, limit: std::time::Duration) {
        let (tx, rx) = oneshot::channel();
        if self
            .tx
            .unbounded_send(Msg::FinishReading(limit, tx))
            .is_ok()
        {
            let _ = rx.await;
        }
    }

    async fn sync_as(&self, cfg: SyncConfig, own: bool) -> Result<SyncOutcome> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Sync(cfg, own, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// Uploads everything on this device to `cfg`'s server as a new history:
    /// the `wipe(keep_data = true)` rebuild (every live record becomes a new
    /// unsynced operation; undo history and trashed records are dropped),
    /// then a sync. For moving to a server that doesn't have the account,
    /// where a plain sync would upload only unsynced changes, if any. A
    /// failed sync leaves the rebuilt data on this device, so syncing again
    /// finishes the upload.
    ///
    /// First probes the server for the account. Unless it answers "no data"
    /// (`ServerProbe::NoData`) nothing is rebuilt, so other devices' tasks
    /// on the server are never replaced: "has data" is `InvalidInput` ("this
    /// server already has data for your account; use join instead"),
    /// unreachable is `SyncUnreachable`, refused is `SyncRejected`, and
    /// anything else `InvalidInput("not a sync server")`.
    ///
    /// Before the rebuild it records the server as this device's pending
    /// upload ([`Engine::pending_upload`]), kept outside the replica, and
    /// clears it after the first successful sync there. Until then a sync or
    /// join to that server runs this again (see `upload_store`), and one to
    /// any other server is refused with [`VelvetError::UploadPending`]: the
    /// rebuilt replica must never be synced to a server that has the
    /// account's history. Joining with `JoinMode::KeepRemote` drops the
    /// rebuilt replica and the marker.
    pub async fn upload_to_server(&self, cfg: SyncConfig) -> Result<SyncOutcome> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Upload(cfg, tx))
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// The server an unfinished [`Engine::upload_to_server`] is for, if any
    /// (its normalized URL). While there is one, syncs and joins to that
    /// server retry the upload, and to any other server are refused with
    /// [`VelvetError::UploadPending`].
    pub async fn pending_upload(&self) -> Result<Option<String>> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::PendingUpload(tx))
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

    /// Destroys the storage and reopens it empty, keeping the time zone, and
    /// drops the pending upload marker ([`Engine::pending_upload`]): this
    /// device holds nothing afterwards, unsynced changes included. If the
    /// wipe fails, the old store stays open (marker included) and the error
    /// is returned; if the wipe succeeds but dropping the marker fails, the
    /// replica is empty, the marker stays and that error is returned (a
    /// retry finishes it). Always publishes when the wipe succeeds.
    pub async fn clear(&self) -> Result<()> {
        self.wipe(false).await
    }

    /// Destroys the storage and reopens it empty, keeping the time zone.
    /// With `keep_data` every record is re-imported as new unsynced
    /// operations (undo history is lost); without, it is [`Engine::clear`].
    /// If the wipe fails, the old store stays open and the error is
    /// returned. Always publishes on success.
    async fn wipe(&self, keep_data: bool) -> Result<()> {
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
    /// would say `ask == false` (else `InvalidInput(CHOOSE_JOIN)`);
    /// when no question is needed it is ignored, except that `KeepRemote`
    /// always discards this device's data. On a retry pass the same
    /// `mode` and `last_client_id` as the first call. The caller stores
    /// `last_client_id` (this key's client id) after this succeeds; the core
    /// keeps nothing. A failure leaves this device's data intact, and
    /// repeating the join converges.
    ///
    /// With `last_client_id == Some(cfg.client_id)` (the same account) and no
    /// `mode` this is a plain sync. With a mode, for a server whose history
    /// isn't this replica's ([`VelvetError::HistoryMismatch`]), the mode runs
    /// as it would for another account.
    ///
    /// `JoinMode::Rejoin` is [`Engine::rejoin`] (whatever `last_client_id`
    /// is), reported as `SyncOutcome { changed, sent: false }`.
    pub async fn join(
        &self,
        cfg: SyncConfig,
        last_client_id: Option<Uuid>,
        mode: Option<JoinMode>,
    ) -> Result<SyncOutcome> {
        self.join_inner(cfg, last_client_id, mode, None).await
    }

    async fn join_inner(
        &self,
        cfg: SyncConfig,
        last: Option<Uuid>,
        mode: Option<JoinMode>,
        fail: Option<&'static str>,
    ) -> Result<SyncOutcome> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Join {
                cfg,
                last,
                mode,
                fail,
                reply: tx,
            })
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    /// [`Engine::join`] that fails at the named step (tests).
    #[cfg(all(test, feature = "native"))]
    pub(crate) async fn join_failing_at(
        &self,
        cfg: SyncConfig,
        last: Option<Uuid>,
        mode: Option<JoinMode>,
        at: &'static str,
    ) -> Result<SyncOutcome> {
        self.join_inner(cfg, last, mode, Some(at)).await
    }

    /// Rejoins the same account after its history was replaced (a key
    /// rotation, or a move to another server: `HistoryMismatch`): takes the
    /// account's history and replays this device's unsynced edits onto it
    /// with the conflict check ([`crate::rejoin::plan`]), then syncs them.
    ///
    /// It runs as a storage wipe: the edits are collected from this replica,
    /// a fresh one pulls the server, the plan is committed (no undo point)
    /// and synced, and only then is the old replica dropped. Any failure
    /// puts the old replica back, unsynced edits included, so a retry starts
    /// over. A server with no data for the account is refused before
    /// anything changes (`InvalidInput`), and so is an account holding none
    /// of the tasks this device synced, after the pull and rolled back
    /// (`HistoryMismatch` with [`crate::rejoin::OTHER_TASKS`]): replay is
    /// for the same tasks under a new history only.
    ///
    /// After a restore ([`Engine::knows_account`], or the account was put back by
    /// another device) this is [`Engine::sync_own`]: what is missing there wasn't
    /// deleted.
    ///
    /// While an upload is pending ([`Engine::pending_upload`]) it is refused
    /// with [`VelvetError::UploadPending`] before anything changes: the
    /// replica was rebuilt for the upload, so its unsynced operations are
    /// every record recreated at the rebuild's time, and replaying them would
    /// recreate tasks, beat the server's newer edits and revive deletes. The
    /// choices then are retrying the upload or `JoinMode::KeepRemote`.
    pub async fn rejoin(&self, cfg: SyncConfig) -> Result<RejoinOutcome> {
        let (tx, rx) = oneshot::channel();
        self.tx
            .unbounded_send(Msg::Rejoin {
                cfg,
                fail: None,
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
            PendingSlot::memory(),
            Journal::Memory,
        )
        .await
    }

    /// [`Engine::open_in_memory`] without the meta record a new store
    /// creates, so it holds no operations: its first [`Engine::sync`] only
    /// pulls (a read-only copy of an account, e.g. to upload it under a new
    /// key with [`Engine::upload_to_server`]). Meant for that copy, not for
    /// commands.
    pub async fn open_in_memory_bare(cfg: EngineConfig) -> Result<Engine> {
        Self::start_with(
            cfg.tz,
            || async { Ok(taskchampion::storage::inmemory::InMemoryStorage::new()) },
            |_| async { Ok(false) },
            PendingSlot::memory(),
            Journal::Memory,
            true,
        )
        .await
    }

    /// Engine over SQLite storage in `dir`, owned by a dedicated thread.
    #[cfg(feature = "native")]
    pub async fn open_sqlite(dir: std::path::PathBuf, cfg: EngineConfig) -> Result<Engine> {
        let wipe_dir = dir.clone();
        let pending = PendingSlot::File(dir.join(PENDING_UPLOAD_FILE));
        let journal = Journal::File(dir.join(JOURNAL_FILE));
        // A crash in the middle of a wipe leaves backups behind: settle them
        // before opening.
        recover_sqlite_backups(&dir);
        Self::start(
            cfg.tz,
            move || {
                let dir = dir.clone();
                async move {
                    std::fs::create_dir_all(&dir).map_err(|e| {
                        VelvetError::Storage(format!("cannot create {}: {e}", dir.display()))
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
            pending,
            journal,
        )
        .await
    }

    /// Engine over IndexedDB storage, owned by a local task.
    #[cfg(target_arch = "wasm32")]
    pub async fn open_indexeddb(db_name: &str, cfg: EngineConfig) -> Result<Engine> {
        let name = db_name.to_string();
        let wipe_name = name.clone();
        let pending = PendingSlot::Idb(format!("{name}-upload-pending"));
        let journal = Journal::Idb(format!("{name}-sync-journal"));
        // A wipe that never finished left a backup: put it back first.
        idb_wipe::recover(&name).await?;
        Self::start(
            cfg.tz,
            move || {
                let name = name.clone();
                async move { Ok(taskchampion::IndexedDbStorage::new(name).await?) }
            },
            move |step| {
                let name = wipe_name.clone();
                async move {
                    match step {
                        WipeStep::Begin => idb_wipe::begin(&name).await.map(|()| false),
                        WipeStep::Commit => idb_wipe::commit(&name).await.map(|()| false),
                        WipeStep::Rollback => idb_wipe::rollback(&name).await.map(|()| true),
                    }
                }
            },
            pending,
            journal,
        )
        .await
    }

    /// Spawns the owner, which creates the storage and store itself (they
    /// need not be `Send`), and waits until opening succeeded or failed.
    ///
    /// `make` opens the storage and may be called again after a wipe; `wipe`
    /// destroys the stored data while no store is open on it (it does nothing
    /// for storage that `make` creates empty each time).
    async fn start<S, F, Fut, W, WFut>(
        tz: Tz,
        make: F,
        wipe: W,
        pending: PendingSlot,
        journal: Journal,
    ) -> Result<Engine>
    where
        S: Storage + 'static,
        F: Fn() -> Fut + MaybeSend + 'static,
        Fut: Future<Output = Result<S>> + 'static,
        W: Fn(WipeStep) -> WFut + MaybeSend + 'static,
        WFut: Future<Output = Result<bool>> + 'static,
    {
        Self::start_with(tz, make, wipe, pending, journal, false).await
    }

    /// [`Engine::start`]; with `bare` the store is opened without a meta
    /// record (see [`Engine::open_in_memory_bare`]).
    async fn start_with<S, F, Fut, W, WFut>(
        tz: Tz,
        make: F,
        wipe: W,
        pending: PendingSlot,
        journal: Journal,
        bare: bool,
    ) -> Result<Engine>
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
        wasm_bindgen_futures::spawn_local(run_owner(
            make, wipe, pending, journal, tz, rx, ready_tx, bare,
        ));
        #[cfg(not(target_arch = "wasm32"))]
        let thread =
            spawn_thread(move || run_owner(make, wipe, pending, journal, tz, rx, ready_tx, bare))?;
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
    #[cfg(all(test, feature = "native"))]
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
        .map_err(|e| VelvetError::Storage(format!("cannot start runtime: {e}")))?;
    std::thread::Builder::new()
        .name("velvet-engine".into())
        .spawn(move || rt.block_on(body()))
        .map_err(|e| VelvetError::Storage(format!("cannot start engine thread: {e}")))
}

/// Opens the store, reports the outcome, then serves messages.
#[allow(clippy::too_many_arguments)] // the owner's storage, and what it answers to
async fn run_owner<S, F, Fut, W, WFut>(
    make: F,
    wipe: W,
    pending: PendingSlot,
    journal: Journal,
    tz: Tz,
    rx: mpsc::UnboundedReceiver<Msg>,
    ready_tx: oneshot::Sender<Result<Arc<Shared>>>,
    bare: bool,
) where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    let store = match make().await {
        Ok(storage) if bare => Store::open_bare(storage, tz).await,
        Ok(storage) => Store::open_readable(storage, tz).await,
        Err(e) => Err(e),
    };
    match store {
        Ok(mut store) => {
            store.keep_journal(journal, false).await;
            let shared = Arc::new(Shared::new(store.index_arc()));
            let _ = ready_tx.send(Ok(shared.clone()));
            owner_loop(store, rx, shared, &make, &wipe, &pending).await;
        }
        Err(e) => {
            let _ = ready_tx.send(Err(e));
        }
    }
}

/// What to log about the migration after a sync: the failure when it is new
/// (`logged` is the one logged last), a note when it has cleared, else nothing.
fn migration_note(now: Option<&str>, logged: &mut Option<String>) -> Option<String> {
    if now == logged.as_deref() {
        return None;
    }
    *logged = now.map(String::from);
    Some(match now {
        Some(e) => {
            format!("velvet: migrating the synced data failed; the next sync tries again: {e}")
        }
        None => "velvet: migrating the synced data worked this time".to_string(),
    })
}

/// A warning for whoever reads the logs: stderr, or the browser console.
fn log_warning(text: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        #[wasm_bindgen::prelude::wasm_bindgen]
        extern "C" {
            #[wasm_bindgen(js_namespace = console)]
            fn warn(s: &str);
        }
        warn(text);
    }
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{text}");
}

/// Handles messages in arrival order until every `Engine` handle is gone.
async fn owner_loop<S, F, Fut, W, WFut>(
    mut store: Store<S>,
    rx: mpsc::UnboundedReceiver<Msg>,
    shared: Arc<Shared>,
    make: &F,
    wipe: &W,
    pending: &PendingSlot,
) where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    use futures::{FutureExt, StreamExt};
    let mut rx = rx.peekable();
    // Publish only when the index really differs from the last published one,
    // so a no-op command costs subscribers nothing. `force` publishes anyway.
    let mut published = store.index_arc();
    // The migration failure last logged, so a failure that repeats at every
    // sync is logged once (see `migration_note`).
    let mut migration_logged: Option<String> = None;
    let mut publish = |store: &Store<S>, force: bool| {
        let now = store.index_arc();
        if force || (!Arc::ptr_eq(&now, &published) && *now != *published) {
            published = now.clone();
            shared.publish(now);
        }
    };
    loop {
        // One version at a time, so that a command never waits for more.
        while store.can_read_earlier()
            && std::pin::Pin::new(&mut rx).peek().now_or_never().is_none()
        {
            store.read_earlier(1).await;
        }
        let Some(msg) = rx.next().await else {
            store.save_journal().await;
            return;
        };
        match msg {
            // Data from a newer Velvet is read, never synced or rebuilt.
            Msg::Sync(_, _, reply) | Msg::Upload(_, reply) if store.needs_update() => {
                let _ = reply.send(Err(VelvetError::UpdateRequired));
            }
            Msg::Join { reply, .. } if store.needs_update() => {
                let _ = reply.send(Err(VelvetError::UpdateRequired));
            }
            Msg::Rejoin { reply, .. } if store.needs_update() => {
                let _ = reply.send(Err(VelvetError::UpdateRequired));
            }
            Msg::AddAs(_, _, reply) if store.needs_update() => {
                let _ = reply.send(Err(VelvetError::UpdateRequired));
            }
            Msg::AddAs(id, t, reply) => {
                let out = store.add_task_as(id, t).await;
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::Exec(cmd, reply) => {
                let out = run_command(&mut store, cmd).await;
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::Sync(cfg, own, reply) => {
                let out = match pending.read().await {
                    Ok(None) if own => store.sync_own(&cfg).await,
                    Ok(None) => store.sync(&cfg).await,
                    Ok(Some(p)) if marker_server(&p.url) == marker_server(&cfg.url) => {
                        let (reopened, out) = upload_store(store, &cfg, pending, make, wipe).await;
                        match reopened {
                            Some(s) => store = s,
                            None => {
                                let _ = reply.send(out);
                                return;
                            }
                        }
                        out
                    }
                    Ok(Some(p)) => Err(VelvetError::UploadPending(marker_server(&p.url))),
                    Err(e) => Err(e),
                };
                if let Some(note) = migration_note(store.migration_error(), &mut migration_logged) {
                    log_warning(&note);
                }
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::PendingUpload(reply) => {
                let _ = reply.send(
                    pending
                        .read()
                        .await
                        .map(|p| p.map(|p| marker_server(&p.url))),
                );
            }
            Msg::SetTz(tz, reply) => {
                let out = store.set_tz(tz).await;
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::Knows(client_id, reply) => {
                let _ = reply.send(store.knows(client_id).await);
            }
            Msg::UploadCopy(_, _, _, reply) if store.needs_update() => {
                let _ = reply.send(Err(VelvetError::UpdateRequired));
            }
            Msg::UploadCopy(cfg, before, restored, reply) => {
                let _ = reply.send(store.upload_copy(&cfg, before, restored).await);
            }
            #[cfg(feature = "native")]
            Msg::FinishReading(limit, reply) => {
                let started = std::time::Instant::now();
                while store.can_read_earlier() && started.elapsed() < limit {
                    store.read_earlier(1).await;
                }
                store.save_journal().await;
                let _ = reply.send(());
            }
            #[cfg(all(test, feature = "native"))]
            Msg::LocalOps(reply) => {
                let _ = reply.send(store.num_local_operations().await);
            }
            Msg::Upload(cfg, reply) => {
                let (reopened, out) = upload_store(store, &cfg, pending, make, wipe).await;
                match reopened {
                    Some(s) => store = s,
                    None => {
                        let _ = reply.send(out);
                        return;
                    }
                }
                // A rebuild replaced the store: publish as a wipe does.
                publish(&store, out.is_ok());
                let _ = reply.send(out);
            }
            Msg::CheckJoin(cfg, last, reply) => {
                let out = check_join(&mut store, &cfg, last).await;
                store.release_connection();
                let _ = reply.send(out);
            }
            Msg::Join {
                cfg,
                last,
                mode,
                fail,
                reply,
            } => {
                // An unfinished upload: only "use the server's tasks" (which
                // drops the rebuilt replica) may go to any server; anything
                // else retries the upload to its server, or is refused.
                let (reopened, out) = match pending.read().await {
                    Err(e) => (Some(store), Err(e)),
                    // Refused while an upload is pending (see `rejoin_store`).
                    Ok(_) if mode == Some(JoinMode::Rejoin) => {
                        let (reopened, out) =
                            rejoin_store(store, &cfg, fail, make, wipe, pending).await;
                        let out = out.map(|o| SyncOutcome {
                            changed: o.changed,
                            sent: false,
                            put_back: 0,
                        });
                        (reopened, out)
                    }
                    Ok(None) => join_store(store, &cfg, last, mode, fail, make, wipe, None).await,
                    Ok(Some(_)) if mode == Some(JoinMode::KeepRemote) => {
                        join_store(store, &cfg, last, mode, fail, make, wipe, Some(pending)).await
                    }
                    Ok(Some(p)) if marker_server(&p.url) == marker_server(&cfg.url) => {
                        upload_store(store, &cfg, pending, make, wipe).await
                    }
                    Ok(Some(p)) => (
                        Some(store),
                        Err(VelvetError::UploadPending(marker_server(&p.url))),
                    ),
                };
                match reopened {
                    Some(s) => store = s,
                    None => {
                        let _ = reply.send(out);
                        return;
                    }
                }
                store.release_connection();
                publish(&store, false);
                let _ = reply.send(out);
            }
            Msg::Rejoin { cfg, fail, reply } => {
                let (reopened, out) = rejoin_store(store, &cfg, fail, make, wipe, pending).await;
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
            Msg::Wipe { keep_data, reply } => {
                let (reopened, out) = wipe_store(store, keep_data, make, wipe, Body::None).await;
                let wiped = out.is_ok();
                // An empty replica has nothing to upload: a marker left
                // behind would refuse syncs elsewhere and re-run the upload.
                let out = match out {
                    Ok(()) if !keep_data => pending.write(None).await,
                    out => out,
                };
                match reopened {
                    Some(s) => store = s,
                    None => {
                        // No store could be reopened: stop, so callers see
                        // "engine stopped" rather than a half-working engine.
                        let _ = reply.send(out);
                        return;
                    }
                }
                publish(&store, wiped);
                let _ = reply.send(out);
            }
        }
    }
}

/// Whether `cfg`'s account is the one this replica belongs to: the last one, one
/// it had before its key was replaced, or one that was put back after a restore
/// from a device that had one of these.
async fn is_own<S: Storage>(
    store: &mut Store<S>,
    cfg: &SyncConfig,
    last: Option<Uuid>,
    remote: &RemoteSummary,
) -> Result<bool> {
    let mut known = store.accounts().await?;
    known.extend(last);
    let put_back = remote.accounts.as_ref();
    let put_back = put_back.filter(|a| a.restored && a.now == cfg.client_id);
    Ok(known.contains(&cfg.client_id)
        || put_back.is_some_and(|a| a.before.iter().any(|id| known.contains(id))))
}

async fn check_join<S: Storage>(
    store: &mut Store<S>,
    cfg: &SyncConfig,
    last: Option<Uuid>,
) -> Result<JoinCheck> {
    let remote = store.probe_remote(cfg).await?;
    let (own_has, local_tasks) = store.own_summary(&remote.record_uuids).await?;
    let same_account = is_own(store, cfg, last, &remote).await?;
    Ok(JoinCheck {
        ask: !same_account && remote.has_data && own_has,
        same_account,
        remote_tasks: remote.tasks,
        local_tasks,
    })
}

fn inject(fail: Option<&'static str>, at: &str) -> Result<()> {
    match fail {
        Some(f) if f == at => Err(VelvetError::Storage(format!("injected failure at {at}"))),
        _ => Ok(()),
    }
}

/// The join (design 5.3). Probes again, so a retry works from the server's
/// current state. Returns the store to keep using (`None`: nothing could be
/// reopened after a failed wipe).
///
/// Retries: callers pass the same `mode` and `last` again. A mode that is not
/// needed (no question) is ignored, except `KeepRemote`.
///
/// With `discard` (a `KeepRemote` join while an upload is pending) the
/// question is not asked: this replica, rebuilt for the upload, is always
/// discarded, as long as the server has the account's data, and the pending
/// upload is cleared once it is.
#[allow(clippy::too_many_arguments)] // the join's inputs plus the owner's storage hooks
async fn join_store<S, F, Fut, W, WFut>(
    mut store: Store<S>,
    cfg: &SyncConfig,
    last: Option<Uuid>,
    mode: Option<JoinMode>,
    fail: Option<&'static str>,
    make: &F,
    wipe: &W,
    discard: Option<&PendingSlot>,
) -> (Option<Store<S>>, Result<SyncOutcome>)
where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    let before = store.index_arc();
    // Same account: the replica already belongs to it, so this is a sync
    // ([`Engine::sync_own`]),
    // unless a mode is asked for (after `HistoryMismatch`, when the server's
    // history is not this replica's: then the mode runs as for another
    // account).
    if last == Some(cfg.client_id) && mode.is_none() {
        let out = store.sync_own(cfg).await;
        return (Some(store), out);
    }
    let remote: RemoteSummary = match store.probe_remote(cfg).await {
        Ok(r) => r,
        Err(e) => return (Some(store), Err(e)),
    };
    if mode.is_none() {
        match is_own(&mut store, cfg, last, &remote).await {
            Ok(false) => {}
            Ok(true) => {
                let out = store.sync_own(cfg).await;
                return (Some(store), out);
            }
            Err(e) => return (Some(store), Err(e)),
        }
    }
    let own_has = match store.own_records(&remote.record_uuids).await {
        Ok(own) => has_data(&own),
        Err(e) => return (Some(store), Err(e)),
    };
    if discard.is_some() && !remote.has_data {
        return (
            Some(store),
            Err(VelvetError::InvalidInput(
                "this server has no tasks for your account: retry the upload instead".into(),
            )),
        );
    }
    // The question is only asked when both sides have data; otherwise there
    // is nothing to choose and `mode` is ignored. Except for keep-remote: what
    // is here may be older copies of the server's tasks with unsent edits,
    // which would upload.
    let keep_remote = mode == Some(JoinMode::KeepRemote) && remote.has_data;
    let mode = if discard.is_some() || keep_remote {
        Some(JoinMode::KeepRemote)
    } else if remote.has_data && own_has {
        match mode {
            Some(m) => Some(m),
            None => {
                return (
                    Some(store),
                    Err(VelvetError::InvalidInput(CHOOSE_JOIN.into())),
                );
            }
        }
    } else {
        None
    };
    let changed = |store: &Store<S>| SyncOutcome {
        changed: *store.index_arc() != *before,
        sent: false,
        put_back: 0,
    };

    // Keep-local runs entirely inside a storage-wipe transaction: nothing of
    // this device reaches the server until the very end, and any failure
    // puts the original replica back, so a retry is a clean keep-local.
    if mode == Some(JoinMode::KeepLocal) {
        let meta = store.index().meta.clone();
        let body = Body::KeepLocal {
            cfg,
            meta: &meta,
            fail,
        };
        let (reopened, out) = wipe_store(store, true, make, wipe, body).await;
        return match reopened {
            Some(s) => {
                let out = out.map(|()| changed(&s));
                (Some(s), out)
            }
            None => (
                None,
                out.map(|()| SyncOutcome {
                    changed: true,
                    sent: false,
                    put_back: 0,
                }),
            ),
        };
    }

    // The account's data replaces what is here: there is nothing here to
    // keep, or it is to be discarded. TaskChampion then starts from the
    // server's snapshot instead of replaying every version, and this device's
    // settings are never sent. Only for an account with current settings: the
    // steps below also see to one that has none or old ones.
    let current = |m: &MetaRecord| m.schema == crate::keys::SCHEMA_VERSION;
    let current = remote.meta.as_ref().is_some_and(current);
    // Never synced: it happens within the sync, without moving the data aside,
    // as another process (`velvet add`) may be at work.
    if current && mode.is_none() && last.is_none() {
        let synced = match store.holds_only_settings().await {
            Ok(true) => store.sync_in_place_of_settings(cfg).await,
            Ok(false) => Ok(None),
            Err(e) => Err(e),
        };
        match synced {
            Ok(None) => {}
            Ok(Some(_)) => {
                let out = changed(&store);
                return (Some(store), Ok(out));
            }
            Err(e) => return (Some(store), Err(e)),
        }
    }
    let replaces = match mode {
        _ if !current => Ok(false),
        Some(JoinMode::KeepRemote) => Ok(true),
        Some(_) => Ok(false),
        None if last.is_none() || own_has => Ok(false),
        None => store.has_unsynced_ops().await.map(|pending| !pending),
    };
    let replaces = match replaces {
        Ok(r) => r,
        Err(e) => return (Some(store), Err(e)),
    };
    if replaces {
        let body = Body::Pull { cfg, fail };
        let (reopened, out) = wipe_store(store, true, make, wipe, body).await;
        // The rebuilt replica is gone: nothing is pending any more.
        let out = match (out, discard) {
            (Ok(()), Some(slot)) => slot.write(None).await,
            (out, _) => out,
        };
        return match reopened {
            Some(s) => {
                let out = out.map(|()| changed(&s));
                (Some(s), out)
            }
            None => (
                None,
                out.map(|()| SyncOutcome {
                    changed: true,
                    sent: false,
                    put_back: 0,
                }),
            ),
        };
    }

    // A replica that synced with another account carries no pending
    // operations and the other account's base version: rebuild it so
    // everything uploads. Keep-remote discards it. With nothing of its own
    // to keep it is discarded too, unless it holds unsynced operations
    // (edits made since its last sync, or a retry of a join that already
    // succeeded), which a rebuild preserves.
    let wipe_keeps_data = match mode {
        Some(JoinMode::KeepRemote) => Some(false),
        _ if last.is_some() => match own_has {
            true => Some(true),
            false => match store.has_unsynced_ops().await {
                Ok(pending) => Some(pending),
                Err(e) => return (Some(store), Err(e)),
            },
        },
        _ => None,
    };
    if let Some(keep) = wipe_keeps_data {
        let (reopened, out) = wipe_store(store, keep, make, wipe, Body::None).await;
        store = match reopened {
            Some(s) => s,
            None => {
                return (
                    None,
                    out.map(|()| SyncOutcome {
                        changed: true,
                        sent: false,
                        put_back: 0,
                    }),
                );
            }
        };
        if let Err(e) = out {
            return (Some(store), Err(e));
        }
        // The rebuilt replica is gone: nothing is pending any more.
        if let (Some(slot), false) = (discard, keep)
            && let Err(e) = slot.write(None).await
        {
            return (Some(store), Err(e));
        }
        if let Err(e) = inject(fail, "after_wipe") {
            return (Some(store), Err(e));
        }
    }
    let fixed = match mode {
        Some(JoinMode::Merge) => store.merge_fixup(&remote).await,
        // Write the account's meta first so its fresh timestamps beat this
        // device's defaults. (An empty server has none: this device's meta
        // uploads.)
        _ => match &remote.meta {
            Some(meta) => store.write_meta(meta).await,
            None => Ok(()),
        },
    };
    if let Err(e) = fixed.and_then(|()| inject(fail, "before_sync")) {
        return (Some(store), Err(e));
    }
    let out = store.sync(cfg).await.map(|_| changed(&store));
    (Some(store), out)
}

/// The URL as [`crate::sync::ServerUrl::parse`] normalizes it (or as given,
/// when it isn't valid: syncing it then fails on its own).
fn normalized(url: &str) -> String {
    crate::sync::ServerUrl::parse(url)
        .map(|u| u.as_str().to_string())
        .unwrap_or_else(|_| url.to_string())
}

/// The server a pending upload is recorded and compared by: the normalized
/// URL without a session's `/s/<token>`, so the marker never holds a token
/// and a new sign-in (a new token) still matches it. A marker written
/// before this, with no `/s/`, is unchanged.
fn marker_server(url: &str) -> String {
    crate::sync::server_of(&normalized(url))
}

/// [`Engine::rejoin`] (and `JoinMode::Rejoin`): collects this replica's
/// unsynced edits, then runs [`Body::Rejoin`] inside a storage wipe. Returns
/// the store to keep using (`None`: nothing could be reopened).
async fn rejoin_store<S, F, Fut, W, WFut>(
    mut store: Store<S>,
    cfg: &SyncConfig,
    fail: Option<&'static str>,
    make: &F,
    wipe: &W,
    pending: &PendingSlot,
) -> (Option<Store<S>>, Result<RejoinOutcome>)
where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    use crate::sync::{ServerProbe, ServerUrl, probe};
    // While an upload is pending, this replica is the one `upload_store`
    // rebuilt: its unsynced operations recreate every record with the
    // rebuild's time, so replaying them would recreate tasks, beat the
    // server's newer edits and revive deletes. Refuse: the choices are
    // retrying the upload or keep-remote.
    match pending.read().await {
        Ok(None) => {}
        Ok(Some(p)) => {
            return (
                Some(store),
                Err(VelvetError::UploadPending(marker_server(&p.url))),
            );
        }
        Err(e) => return (Some(store), Err(e)),
    }
    // Rejoining an empty account would replace this replica with nothing
    // and keep only the edits to records the server has: refuse first.
    let server = match ServerUrl::parse(&cfg.url) {
        Ok(s) => s,
        Err(e) => return (Some(store), Err(e)),
    };
    if probe(&server, cfg.client_id).await == ServerProbe::NoData {
        return (
            Some(store),
            Err(VelvetError::InvalidInput(crate::rejoin::NO_TASKS.into())),
        );
    }
    let own = match store.probe_remote(cfg).await {
        Ok(remote) => is_own(&mut store, cfg, None, &remote).await,
        Err(e) => Err(e),
    };
    match own {
        Ok(false) => {}
        Ok(true) => {
            let out = store.sync_own(cfg).await.map(|o| RejoinOutcome {
                changed: o.changed,
                applied: o.put_back,
                left_out: 0,
            });
            return (Some(store), out);
        }
        Err(e) => return (Some(store), Err(e)),
    }
    let edits = match store.unsynced_operations().await {
        Ok(ops) => crate::rejoin::collect(&ops),
        Err(e) => return (Some(store), Err(e)),
    };
    let before = store.index_arc();
    // The live tasks this device synced (not created by its unsynced ops):
    // if the account has none of them, it holds other tasks, and rejoining
    // would drop these. Trashed tasks don't count: a rotation's upload
    // leaves them out.
    let synced: std::collections::BTreeSet<Uuid> = before
        .tasks
        .values()
        .filter(|t| t.status != crate::model::TaskStatus::Deleted)
        .map(|t| t.id.0)
        .filter(|id| !edits.created.contains(id))
        .collect();
    let mut counts = (0, 0);
    let body = Body::Rejoin {
        cfg,
        edits: &edits,
        synced: &synced,
        fail,
        counts: &mut counts,
    };
    // `keep_data`: storage that can't put the old replica back itself
    // (memory) gets its records re-imported rather than nothing.
    let (reopened, out) = wipe_store(store, true, make, wipe, body).await;
    let (applied, left_out) = counts;
    let Some(store) = reopened else {
        return (
            None,
            out.map(|()| RejoinOutcome {
                changed: true,
                applied,
                left_out,
            }),
        );
    };
    if let Err(e) = out {
        return (Some(store), Err(e));
    }
    let changed = *store.index_arc() != *before;
    (
        Some(store),
        Ok(RejoinOutcome {
            changed,
            applied,
            left_out,
        }),
    )
}

/// An [`Engine::upload_to_server`] that hasn't finished.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct PendingUpload {
    /// The server the replica was rebuilt for ([`marker_server`]).
    url: String,
    /// The first version the upload added there, once the server accepted
    /// it, even if the sync failed afterwards.
    #[serde(default)]
    first_version: Option<Uuid>,
}

/// The file next to the SQLite database that holds the pending upload.
#[cfg(feature = "native")]
const PENDING_UPLOAD_FILE: &str = "upload-pending.json";

/// What the syncs of the replica beside it brought and sent (see
/// [`crate::store::journal`]).
#[cfg(feature = "native")]
const JOURNAL_FILE: &str = "sync-journal.jsonl";

/// Where the pending upload is kept: beside the replica, never in it (the
/// replica's records sync to other devices, and a wipe replaces it). Only the
/// owner task touches it.
enum PendingSlot {
    /// In-memory engines: for the engine's lifetime.
    Memory(Mutex<Option<PendingUpload>>),
    /// A JSON file beside the SQLite database.
    #[cfg(feature = "native")]
    File(std::path::PathBuf),
    /// An IndexedDB database of its own (named here).
    #[cfg(target_arch = "wasm32")]
    Idb(String),
}

impl PendingSlot {
    fn memory() -> PendingSlot {
        PendingSlot::Memory(Mutex::new(None))
    }

    async fn read(&self) -> Result<Option<PendingUpload>> {
        let json = match self {
            PendingSlot::Memory(m) => {
                return Ok(m.lock().unwrap_or_else(|e| e.into_inner()).clone());
            }
            #[cfg(feature = "native")]
            PendingSlot::File(path) => match std::fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => {
                    return Err(VelvetError::Storage(format!(
                        "cannot read {}: {e}",
                        path.display()
                    )));
                }
            },
            #[cfg(target_arch = "wasm32")]
            PendingSlot::Idb(name) => match idb_pending::read(name).await? {
                Some(s) => s,
                None => return Ok(None),
            },
        };
        serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| VelvetError::Corrupt(format!("pending upload record: {e}")))
    }

    async fn write(&self, value: Option<&PendingUpload>) -> Result<()> {
        let json = value.map(|v| serde_json::to_string(v).expect("pending upload serializes"));
        match self {
            PendingSlot::Memory(m) => {
                *m.lock().unwrap_or_else(|e| e.into_inner()) = value.cloned();
                Ok(())
            }
            #[cfg(feature = "native")]
            PendingSlot::File(path) => {
                let io = |what: &str, p: &std::path::Path, e: std::io::Error| {
                    VelvetError::Storage(format!("cannot {what} {}: {e}", p.display()))
                };
                match json {
                    None => fs_retry(|| std::fs::remove_file(path))
                        .await
                        .map_err(|e| io("remove", path, e)),
                    Some(json) => {
                        // Written aside, then renamed over: never half a record.
                        let tmp = path.with_extension("json.tmp");
                        if let Some(dir) = path.parent() {
                            std::fs::create_dir_all(dir).map_err(|e| io("create", dir, e))?;
                        }
                        let mut file =
                            std::fs::File::create(&tmp).map_err(|e| io("create", &tmp, e))?;
                        std::io::Write::write_all(&mut file, json.as_bytes())
                            .and_then(|()| file.sync_all())
                            .map_err(|e| io("write", &tmp, e))?;
                        drop(file);
                        fs_retry(|| std::fs::rename(&tmp, path))
                            .await
                            .map_err(|e| io("write", path, e))
                    }
                }
            }
            #[cfg(target_arch = "wasm32")]
            PendingSlot::Idb(name) => idb_pending::write(name, json.as_deref()).await,
        }
    }
}

/// [`Engine::upload_to_server`], and every sync or join (other than
/// `KeepRemote`) to the server of a pending upload, which is a retry of it.
///
/// - The probe answers "no data": the pending upload is recorded (before the
///   rebuild, so a failure anywhere after leaves it set), the replica is
///   rebuilt (`wipe(keep_data = true)`) and synced. Success clears it.
/// - The probe answers "has data" while this upload is pending: the history
///   there may be this device's own upload, which got there before the sync
///   failed. Then a plain sync is safe and finishes the upload (see
///   [`own_upload_there`]); otherwise it is refused, so the rebuilt replica
///   is never synced over another history.
/// - Anything else is refused before anything changes
///   ([`crate::sync::upload_refusal`]).
async fn upload_store<S, F, Fut, W, WFut>(
    store: Store<S>,
    cfg: &SyncConfig,
    slot: &PendingSlot,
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
    use crate::sync::{ServerProbe, ServerUrl, probe, upload_refusal};
    let mut store = store;
    let server = match ServerUrl::parse(&cfg.url) {
        Ok(s) => s,
        Err(e) => return (Some(store), Err(e)),
    };
    let url = marker_server(server.as_str());
    let pending = match slot.read().await {
        Ok(p) => p.filter(|p| marker_server(&p.url) == url),
        Err(e) => return (Some(store), Err(e)),
    };
    let before = store.index_arc();
    match probe(&server, cfg.client_id).await {
        ServerProbe::NoData => {}
        ServerProbe::HasData if pending.is_some() => {
            let pending = pending.expect("checked above");
            let own = own_upload_there(&mut store, cfg, &pending).await;
            let out = match own {
                Ok(true) => match store.sync(cfg).await {
                    Ok(o) => slot.write(None).await.map(|()| o),
                    Err(e) => Err(e),
                },
                Ok(false) => Err(upload_refusal(ServerProbe::HasData)),
                Err(e) => Err(e),
            };
            return (Some(store), out);
        }
        other => return (Some(store), Err(upload_refusal(other))),
    }
    let mark = PendingUpload {
        url,
        first_version: None,
    };
    if let Err(e) = slot.write(Some(&mark)).await {
        return (Some(store), Err(e));
    }
    let (reopened, out) = wipe_store(store, true, make, wipe, Body::None).await;
    let mut store = match reopened {
        Some(s) => s,
        None => {
            return (
                None,
                out.map(|()| SyncOutcome {
                    changed: true,
                    sent: false,
                    put_back: 0,
                }),
            );
        }
    };
    // A failed rebuild leaves the marker: the retry rebuilds again.
    if let Err(e) = out {
        return (Some(store), Err(e));
    }
    let (out, first) = store.sync_recording(cfg).await;
    let noted = match (&out, first) {
        (Ok(_), _) => slot.write(None).await,
        (Err(_), Some(v)) => {
            let mark = PendingUpload {
                first_version: Some(v),
                ..mark
            };
            slot.write(Some(&mark)).await
        }
        (Err(_), None) => Ok(()),
    };
    let out = out.and_then(|o| {
        noted.map(|()| SyncOutcome {
            changed: *store.index_arc() != *before,
            sent: o.sent,
            put_back: 0,
        })
    });
    (Some(store), out)
}

/// Whether the account's history on `cfg`'s server is this device's own
/// pending upload, so a plain sync of this replica there is safe:
/// - the replica has no unsynced operations: the sync can only pull, and
///   TaskChampion refuses a history that doesn't continue the replica's base
///   (the upload finished, but the marker wasn't cleared); or
/// - the first version there is the one this device's upload added (noted
///   when the server accepted it): the sync replays this device's own
///   operations, then sends the rest (the sync failed after that version,
///   e.g. on the snapshot or a later batch).
///
/// When the server's reply to that first version was lost, the version is
/// unknown, and the answer is `false`: "Use the server's tasks" then gets
/// the uploaded tasks back.
async fn own_upload_there<S: Storage>(
    store: &mut Store<S>,
    cfg: &SyncConfig,
    pending: &PendingUpload,
) -> Result<bool> {
    if !store.has_unsynced_ops().await? {
        return Ok(true);
    }
    match pending.first_version {
        Some(v) => Ok(crate::sync::first_version(cfg).await? == Some(v)),
        None => Ok(false),
    }
}

/// What to do on the fresh store between the wipe's `Begin` and `Commit`.
enum Body<'a> {
    /// Nothing (a plain wipe or rebuild).
    None,
    /// Keep-local: pull the account's records into the empty store, replace
    /// them with this device's records and meta, and push. Nothing reaches
    /// the server before the final sync, so a failure anywhere rolls back to
    /// the original replica.
    KeepLocal {
        cfg: &'a SyncConfig,
        meta: &'a MetaRecord,
        fail: Option<&'static str>,
    },
    /// Rejoin: pull the account's history into the empty store, replay this
    /// device's unsynced `edits` with the conflict check, commit and push.
    /// As with keep-local, a failure anywhere rolls back to the original
    /// replica. `counts` gets [`Store::replay`]'s.
    Rejoin {
        cfg: &'a SyncConfig,
        edits: &'a crate::rejoin::Edits,
        /// This device's synced live task ids ([`crate::rejoin::other_tasks`]).
        synced: &'a std::collections::BTreeSet<Uuid>,
        fail: Option<&'static str>,
        counts: &'a mut (usize, usize),
    },
    /// Take the account's data in place of this device's. As with keep-local,
    /// a failure rolls back to the original replica; the error stays the
    /// sync's own.
    Pull {
        cfg: &'a SyncConfig,
        fail: Option<&'static str>,
    },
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
    body: Body<'_>,
) -> (Option<Store<S>>, Result<()>)
where
    S: Storage,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<S>>,
    W: Fn(WipeStep) -> WFut,
    WFut: Future<Output = Result<bool>>,
{
    let tz = store.tz();
    let journal = store.journal();
    let records = if keep_data {
        match store.export_all().await {
            Ok(r) => r,
            Err(e) => return (Some(store), Err(e)),
        }
    } else {
        Vec::new()
    };
    // A rebuild that syncs goes on with this connection.
    let connection = match body {
        Body::None => None,
        _ => store.take_connection(),
    };
    let keeps_error = matches!(body, Body::Pull { .. });
    let rejoins = matches!(body, Body::Rejoin { .. });
    let had = store.index_arc();
    // An open SQLite handle would block moving its file, so close the store
    // first.
    drop(store);

    let rebuilt: Result<Store<S>> = async {
        wipe(WipeStep::Begin).await?;
        let storage = make().await?;
        let mut fresh = match body {
            // No meta record of its own: nothing may upload on the pull.
            Body::KeepLocal { .. } | Body::Rejoin { .. } | Body::Pull { .. } => {
                Store::open_bare(storage, tz).await?
            }
            Body::None => Store::open_readable(storage, tz).await?,
        };
        fresh.hand_connection(connection);
        match body {
            Body::None => {
                if keep_data {
                    // Cloned: the export must survive a failed import.
                    // Trashed records stay behind: a new account has no use for them.
                    let live = records
                        .iter()
                        .filter(|(_, props)| {
                            props.get("status").map(String::as_str) != Some("deleted")
                        })
                        .cloned()
                        .collect();
                    fresh.import_as_new(live).await?;
                }
            }
            Body::KeepLocal { cfg, meta, fail } => {
                fresh.sync(cfg).await?;
                inject(fail, "after_pull")?;
                fresh.replace_all_with(records.clone(), meta).await?;
                inject(fail, "after_commit")?;
                fresh.sync(cfg).await?;
                inject(fail, "after_push")?;
            }
            Body::Rejoin {
                cfg,
                edits,
                synced,
                fail,
                counts,
            } => {
                fresh.sync(cfg).await?;
                inject(fail, "after_pull")?;
                let pulled = fresh.index_arc();
                if crate::rejoin::other_tasks(synced, |id| pulled.tasks.contains_key(&TaskId(*id)))
                {
                    return Err(VelvetError::HistoryMismatch(
                        crate::rejoin::OTHER_TASKS.into(),
                    ));
                }
                *counts = fresh.replay(edits).await?;
                inject(fail, "after_commit")?;
                fresh.sync(cfg).await?;
                inject(fail, "after_push")?;
            }
            Body::Pull { cfg, fail } => {
                inject(fail, "after_wipe")?;
                fresh.sync(cfg).await?;
                inject(fail, "after_pull")?;
            }
        }
        // The commit point. If it fails the wipe failed: `fresh` is dropped
        // on the way out and the rollback below runs.
        wipe(WipeStep::Commit).await?;
        Ok(fresh)
    }
    .await;
    match rebuilt {
        Ok(mut fresh) => {
            // The same account under another key: the journal goes on, as a
            // restored server may have the old one again.
            let has = &fresh.index().tasks;
            let same = rejoins || (keeps_error && had.tasks.keys().any(|id| has.contains_key(id)));
            fresh.keep_journal(journal, !same).await;
            (Some(fresh), Ok(()))
        }
        Err(e) => {
            // The failed rebuild's store is gone (dropped above). Put the
            // previous data back: storage that keeps it aside restores it
            // itself; otherwise re-import the export into whatever opens.
            let by_storage = wipe(WipeStep::Rollback).await.unwrap_or(false);
            let back = match make().await {
                Ok(storage) => Store::open_readable(storage, tz).await.ok(),
                Err(_) => None,
            };
            let back = match back {
                Some(mut s) => {
                    s.keep_journal(journal, !by_storage).await;
                    Some(s)
                }
                None => None,
            };
            // Re-imported whole, trashed records included (unlike the
            // `Body::None` rebuild for a new account): this puts the previous
            // data back, and deleted records must stay deleted rather than
            // vanish. Only storage that can't restore itself (memory, used
            // for tests and previews) gets here.
            let (back, restored) = match back {
                Some(mut s) if !by_storage && keep_data => {
                    let ok = s.import_as_new(records).await.is_ok();
                    (Some(s), ok)
                }
                Some(s) => (Some(s), by_storage),
                None => (None, false),
            };
            // A refused rejoin keeps its kind once the replica is back:
            // callers offer the other choices. So does a failed pull: they
            // tell offline from signed out.
            if restored && (keeps_error || crate::rejoin::is_other_tasks(&e)) {
                return (back, Err(e));
            }
            let note = if restored {
                "; previous data restored"
            } else if keep_data || by_storage {
                "; previous data could NOT be restored"
            } else {
                ""
            };
            (
                back,
                Err(VelvetError::Storage(format!("wipe failed: {e}{note}"))),
            )
        }
    }
}

async fn run_command<S: Storage>(store: &mut Store<S>, cmd: Command) -> Result<CommandOutput> {
    use CommandOutput as O;
    // Data from a newer Velvet is read, never changed: only the exports and the
    // import preview work.
    if store.needs_update()
        && !matches!(
            cmd,
            Command::ExportJson
                | Command::ExportTaskwarrior
                | Command::PreviewTaskwarriorImport { .. }
        )
    {
        return Err(VelvetError::UpdateRequired);
    }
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
        Command::SetStarredSort { sort } => {
            store.set_starred_sort(sort).await?;
            O::Done
        }
        Command::RenameTag { tag, name, merge } => {
            O::Count(store.rename_tag(&tag, &name, merge).await?)
        }
        Command::DeleteTag { tag } => O::Count(store.delete_tag(&tag).await?),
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
        Command::CompleteReminded { id, fire_at } => {
            O::Successor(store.complete_reminded(id, fire_at).await?)
        }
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
        Command::ExportTaskwarrior => O::Export(store.export_taskwarrior().await?),
        Command::PreviewTaskwarriorImport { json } => {
            O::TwPreview(store.import_taskwarrior(&json, false).await?)
        }
        Command::ImportTaskwarrior { json } => {
            O::TwPreview(store.import_taskwarrior(&json, true).await?)
        }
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

/// Every file [`Engine::open_sqlite`] may keep in its directory: the SQLite
/// database and its auxiliary files, a wipe's backups and marker, and the
/// pending-upload record and the sync journal with their temporary files. For removing a device's
/// data (`velvet logout --remove-data`) without listing them anywhere else.
#[cfg(feature = "native")]
pub fn sqlite_data_files() -> Vec<String> {
    SQLITE_FILES
        .iter()
        .map(|f| f.to_string())
        .chain(SQLITE_FILES.iter().map(|f| format!("{f}{BACKUP_SUFFIX}")))
        .chain([
            WIPE_MARKER.to_string(),
            PENDING_UPLOAD_FILE.to_string(),
            // `PendingSlot::File` writes it aside, then renames it over.
            format!("{PENDING_UPLOAD_FILE}.tmp"),
            JOURNAL_FILE.to_string(),
            // Written aside when it is made shorter.
            JOURNAL_FILE.replace("jsonl", "tmp"),
        ])
        .collect()
}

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
        VelvetError::Storage(format!("cannot {what} {}: {e}", path.display()))
    };
    let bak = |name: &str| dir.join(format!("{name}{BACKUP_SUFFIX}"));
    let marker = dir.join(WIPE_MARKER);
    match step {
        WipeStep::Begin => {
            // A marker means an earlier wipe has not settled: its backups are
            // the real data, so touch nothing.
            if marker.exists() {
                return Err(VelvetError::Storage(format!(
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
                    eprintln!("velvet: cannot remove {}: {e}", backup.display());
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
                "velvet: cannot restore wipe backups in {}: {e}",
                dir.display()
            ),
        }
        return;
    }
    for name in SQLITE_FILES {
        let bak = dir.join(format!("{name}{BACKUP_SUFFIX}"));
        if bak.exists() {
            eprintln!("velvet: removing stale wipe backup {}", bak.display());
            let _ = std::fs::remove_file(&bak);
        }
    }
}

/// The IndexedDB wipe, with the same protocol as the SQLite one: the stored
/// data is copied into a backup database `<name>-wipe-bak`, whose `pending`
/// flag is written in the same transaction as the copy, before the main
/// database is cleared. `commit` clears the flag (the commit point) and then
/// deletes the backup; `rollback` and `recover` (run at open, after a crash
/// or a closed tab) copy a flagged backup back into the main database, and
/// delete an unflagged one.
///
/// TaskChampion's storage never closes its connection when dropped, so the
/// main database is never deleted, only cleared. The backup is ours: every
/// connection to it is closed here.
#[cfg(target_arch = "wasm32")]
mod idb_wipe {
    use crate::error::{Result, VelvetError};
    use idb::event::DatabaseEvent;
    use wasm_bindgen::JsValue;

    const FLAG_STORE: &str = "velvet_wipe_flag";
    const FLAG_KEY: &str = "pending";

    /// `(store name, [(key, value)])` for every object store.
    type Dump = Vec<(String, Vec<(JsValue, JsValue)>)>;

    fn backup_name(name: &str) -> String {
        format!("{name}-wipe-bak")
    }

    fn fail(what: &str) -> impl Fn(idb::Error) -> VelvetError + '_ {
        move |e| VelvetError::Storage(format!("IndexedDB {what}: {e}"))
    }

    async fn open(name: &str) -> Result<idb::Database> {
        let f = fail("open");
        idb::Factory::new()
            .map_err(&f)?
            .open(name, None)
            .map_err(&f)?
            .await
            .map_err(&f)
    }

    async fn delete(name: &str) -> Result<()> {
        let f = fail("delete");
        idb::Factory::new()
            .map_err(&f)?
            .delete(name)
            .map_err(&f)?
            .await
            .map_err(&f)
    }

    /// The backup database, if it exists. (Opening a missing database creates
    /// an empty one, which is removed again.)
    async fn open_backup(name: &str) -> Result<Option<idb::Database>> {
        let db = open(&backup_name(name)).await?;
        if db.store_names().is_empty() {
            db.close();
            delete(&backup_name(name)).await?;
            return Ok(None);
        }
        Ok(Some(db))
    }

    async fn flagged(db: &idb::Database) -> Result<bool> {
        let f = fail("read flag");
        if !db.store_names().iter().any(|n| n == FLAG_STORE) {
            return Ok(false);
        }
        let tx = db
            .transaction(&[FLAG_STORE], idb::TransactionMode::ReadOnly)
            .map_err(&f)?;
        let keys = tx
            .object_store(FLAG_STORE)
            .map_err(&f)?
            .get_all_keys(None, None)
            .map_err(&f)?
            .await
            .map_err(&f)?;
        tx.await.map_err(&f)?;
        Ok(!keys.is_empty())
    }

    /// Every record of every object store except `skip`.
    async fn dump(db: &idb::Database, skip: Option<&str>) -> Result<Dump> {
        let f = fail("read");
        let names: Vec<String> = db
            .store_names()
            .into_iter()
            .filter(|n| Some(n.as_str()) != skip)
            .collect();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let tx = db
            .transaction(&names, idb::TransactionMode::ReadOnly)
            .map_err(&f)?;
        let mut out = Vec::new();
        for n in &names {
            let store = tx.object_store(n).map_err(&f)?;
            let keys = store
                .get_all_keys(None, None)
                .map_err(&f)?
                .await
                .map_err(&f)?;
            let vals = store.get_all(None, None).map_err(&f)?.await.map_err(&f)?;
            out.push((n.clone(), keys.into_iter().zip(vals).collect()));
        }
        tx.await.map_err(&f)?;
        Ok(out)
    }

    /// Writes `dump` into `db` in one transaction (clearing first when
    /// `clear`), plus the pending flag when `flag`.
    async fn fill(db: &idb::Database, dump: &Dump, clear: bool, flag: bool) -> Result<()> {
        let f = fail("write");
        let mut names: Vec<String> = dump.iter().map(|(n, _)| n.clone()).collect();
        if flag {
            names.push(FLAG_STORE.to_string());
        }
        if names.is_empty() {
            return Ok(());
        }
        let tx = db
            .transaction(&names, idb::TransactionMode::ReadWrite)
            .map_err(&f)?;
        for (n, rows) in dump {
            let store = tx.object_store(n).map_err(&f)?;
            if clear {
                store.clear().map_err(&f)?;
            }
            for (k, v) in rows {
                store.put(v, Some(k)).map_err(&f)?;
            }
        }
        if flag {
            tx.object_store(FLAG_STORE)
                .map_err(&f)?
                .put(&JsValue::TRUE, Some(&JsValue::from_str(FLAG_KEY)))
                .map_err(&f)?;
        }
        tx.await.map_err(&f)?;
        Ok(())
    }

    /// Copies the main database into a flagged backup, then clears it.
    pub(super) async fn begin(name: &str) -> Result<()> {
        // An earlier wipe that has not settled holds the real data: touch
        // nothing.
        if let Some(old) = open_backup(name).await? {
            let pending = flagged(&old).await;
            old.close();
            if pending? {
                return Err(VelvetError::Storage(
                    "a previous wipe is unfinished (backup flagged)".into(),
                ));
            }
            delete(&backup_name(name)).await?;
        }
        let main = open(name).await?;
        let data = dump(&main, None).await;
        main.close();
        let data = data?;

        let f = fail("create backup");
        let stores: Vec<String> = data.iter().map(|(n, _)| n.clone()).collect();
        let mut req = idb::Factory::new()
            .map_err(&f)?
            .open(&backup_name(name), Some(1))
            .map_err(&f)?;
        req.on_upgrade_needed(move |ev| {
            if let Ok(db) = ev.database() {
                for n in stores.iter().map(String::as_str).chain([FLAG_STORE]) {
                    let _ = db.create_object_store(n, idb::ObjectStoreParams::new());
                }
            }
        });
        let bak = req.await.map_err(&f)?;
        let filled = fill(&bak, &data, false, true).await;
        bak.close();
        filled?;
        clear(name).await
    }

    /// Empties every object store of the main database.
    async fn clear(name: &str) -> Result<()> {
        let f = fail("wipe");
        let db = open(name).await?;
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
        wiped.map_err(&f)
    }

    /// The commit point: clear the flag, then drop the backup (best effort,
    /// an unflagged backup is deleted at the next open).
    pub(super) async fn commit(name: &str) -> Result<()> {
        let Some(bak) = open_backup(name).await? else {
            return Ok(());
        };
        let f = fail("commit");
        let cleared = async {
            let tx = bak.transaction(&[FLAG_STORE], idb::TransactionMode::ReadWrite)?;
            tx.object_store(FLAG_STORE)?.clear()?;
            tx.await?;
            Ok(())
        }
        .await;
        bak.close();
        cleared.map_err(&f)?;
        let _ = delete(&backup_name(name)).await;
        Ok(())
    }

    /// Puts a flagged backup back into the main database and removes it; an
    /// unflagged or missing one is just removed (the main database was never
    /// cleared).
    async fn restore(name: &str) -> Result<()> {
        let Some(bak) = open_backup(name).await? else {
            return Ok(());
        };
        let data = match flagged(&bak).await {
            Ok(true) => dump(&bak, Some(FLAG_STORE)).await.map(Some),
            Ok(false) => Ok(None),
            Err(e) => Err(e),
        };
        bak.close();
        if let Some(data) = data? {
            let main = open(name).await?;
            let filled = fill(&main, &data, true, false).await;
            main.close();
            filled?;
        }
        delete(&backup_name(name)).await
    }

    pub(super) async fn rollback(name: &str) -> Result<()> {
        restore(name).await
    }

    /// At open: settle whatever an interrupted wipe left behind.
    pub(super) async fn recover(name: &str) -> Result<()> {
        restore(name).await
    }
}

/// The pending upload in IndexedDB: one string under one key, in a
/// database of its own, so the wipe (which copies and clears the replica's
/// database) never touches it. Every connection is closed after use.
#[cfg(target_arch = "wasm32")]
mod idb_pending {
    use crate::error::{Result, VelvetError};
    use wasm_bindgen::JsValue;

    const STORE: &str = "pending";
    const KEY: &str = "upload";

    fn fail(what: &str) -> impl Fn(idb::Error) -> VelvetError + '_ {
        move |e| VelvetError::Storage(format!("IndexedDB pending upload {what}: {e}"))
    }

    async fn open(name: &str) -> Result<idb::Database> {
        let f = fail("open");
        let mut req = idb::Factory::new()
            .map_err(&f)?
            .open(name, Some(1))
            .map_err(&f)?;
        req.on_upgrade_needed(|ev| {
            use idb::event::DatabaseEvent;
            if let Ok(db) = ev.database() {
                let _ = db.create_object_store(STORE, idb::ObjectStoreParams::new());
            }
        });
        req.await.map_err(&f)
    }

    pub(super) async fn read(name: &str) -> Result<Option<String>> {
        let f = fail("read");
        let db = open(name).await?;
        let got = async {
            let tx = db.transaction(&[STORE], idb::TransactionMode::ReadOnly)?;
            let v = tx.object_store(STORE)?.get(JsValue::from_str(KEY))?.await?;
            tx.await?;
            Ok::<_, idb::Error>(v)
        }
        .await;
        db.close();
        Ok(got.map_err(&f)?.and_then(|v| v.as_string()))
    }

    pub(super) async fn write(name: &str, value: Option<&str>) -> Result<()> {
        let f = fail("write");
        let db = open(name).await?;
        let done = async {
            let tx = db.transaction(&[STORE], idb::TransactionMode::ReadWrite)?;
            let store = tx.object_store(STORE)?;
            let key = JsValue::from_str(KEY);
            match value {
                Some(v) => {
                    store.put(&JsValue::from_str(v), Some(&key))?;
                }
                None => {
                    store.delete(key)?;
                }
            }
            tx.await?;
            Ok::<_, idb::Error>(())
        }
        .await;
        db.close();
        done.map_err(&f)
    }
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

    #[test]
    fn a_migration_failure_is_logged_once_and_its_end_noted() {
        let mut logged = None;
        assert_eq!(migration_note(None, &mut logged), None);
        let first = migration_note(Some("disk full"), &mut logged).unwrap();
        assert!(first.contains("disk full"), "{first}");
        assert_eq!(migration_note(Some("disk full"), &mut logged), None);
        assert!(
            migration_note(Some("locked"), &mut logged)
                .unwrap()
                .contains("locked")
        );
        assert!(
            migration_note(None, &mut logged)
                .unwrap()
                .contains("worked")
        );
        assert_eq!(migration_note(None, &mut logged), None);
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
            nag: None,
            priority: None,
            tags: vec![],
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

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn failed_open_is_a_typed_error() {
        // A plain file where the data directory should be.
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("not-a-dir");
        std::fs::write(&file, b"x").unwrap();
        let err = Engine::open_sqlite(file, cfg()).await.err().unwrap();
        assert!(matches!(err, VelvetError::Storage(_)), "{err:?}");
    }

    #[tokio::test]
    async fn sync_and_set_tz_after_stop_give_the_stopped_error() {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        drop(rx);
        let e = Engine::from_parts_for_test(tx);
        let stopped: Result<()> = Err(VelvetError::Storage("engine stopped".into()));
        let server = crate::sync::ServerUrl::parse("http://127.0.0.1:9").unwrap();
        let k = crate::test_support::PlainClient::new(server.as_str());
        assert_eq!(e.sync(k.config(false)).await.map(|_| ()), stopped);
        assert_eq!(e.set_tz(chrono_tz::Asia::Tokyo).await, stopped);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn sync_publishes_only_when_it_changed_something() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let k = crate::test_support::Account::new(&srv).await;
        let a = Engine::open_in_memory(cfg()).await.unwrap();
        let b = Engine::open_in_memory(cfg()).await.unwrap();
        a.exec(Command::AddTask(new_task("from a"))).await.unwrap();
        let out = a.sync(k.config(false)).await.unwrap();
        // Its own add went up; nothing came down.
        assert!(out.sent && !out.changed, "{out:?}");
        // Nothing new for `a`: no publish, nothing sent.
        let rev = a.revision();
        let out = a.sync(k.config(false)).await.unwrap();
        assert!(!out.changed && !out.sent, "{out:?}");
        assert_eq!(a.revision(), rev);
        // `b` pulls the task: one publish, and the snapshot has it.
        let mut rx = b.subscribe();
        let before = b.revision();
        // (A new device also sends the meta record it made when it opened.)
        assert!(b.sync(k.config(false)).await.unwrap().changed);
        assert_eq!(b.revision(), before + 1);
        assert_eq!(rx.next().await, Some(before + 1));
        assert!(b.snapshot().tasks.values().any(|t| t.title == "from a"));
        // Syncing again changes nothing, sends nothing and publishes nothing.
        let out = b.sync(k.config(false)).await.unwrap();
        assert!(!out.changed && !out.sent, "{out:?}");
        assert_eq!(b.revision(), before + 1);
    }

    #[tokio::test]
    async fn after_set_tz_reminders_and_new_tasks_use_the_new_zone() {
        use chrono::{NaiveDate, NaiveTime, TimeZone, Utc};
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        let (from, to) = (
            Utc.with_ymd_and_hms(2026, 12, 8, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 12, 12, 0, 0, 0).unwrap(),
        );
        let mut early = new_task("before the change");
        early.when = Some(crate::When::AllDay(day));
        e.exec(Command::AddTask(early)).await.unwrap();
        let fire = |e: &Engine| {
            crate::views::reminders(&e.snapshot(), from, to, nine)
                .into_iter()
                .map(|r| (r.title, r.fire_at))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fire(&e),
            [(
                "before the change".to_string(),
                Utc.with_ymd_and_hms(2026, 12, 10, 9, 0, 0).unwrap()
            )]
        );

        let tokyo = chrono_tz::Asia::Tokyo;
        e.set_tz(tokyo).await.unwrap();
        // The all-day task now fires at 09:00 Tokyo time (00:00 UTC), same date.
        assert_eq!(
            fire(&e),
            [(
                "before the change".to_string(),
                Utc.with_ymd_and_hms(2026, 12, 10, 0, 0, 0).unwrap()
            )]
        );
        // A task created afterwards with a date-only `when` is stored against
        // local noon in the new zone, and reads back as the same date.
        let mut late = new_task("after the change");
        late.when = Some(crate::When::AllDay(day));
        let CommandOutput::Task(id) = e.exec(Command::AddTask(late)).await.unwrap() else {
            panic!("expected a task id")
        };
        let t = e.snapshot().task(id).unwrap().clone();
        assert_eq!(t.when, Some(crate::When::AllDay(day)));
        let CommandOutput::Export(out) = e.exec(Command::ExportJson).await.unwrap() else {
            panic!("expected an export")
        };
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let rec = v["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["uuid"] == id.to_string().as_str())
            .unwrap();
        let scheduled = crate::keys::decode_ts(rec["data"]["scheduled"].as_str().unwrap());
        assert_eq!(
            scheduled,
            Some(Utc.with_ymd_and_hms(2026, 12, 9, 15, 0, 0).unwrap()),
            "local midnight in Tokyo, not midnight UTC"
        );
        assert_eq!(fire(&e).len(), 2);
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
        assert!(matches!(bad, Err(VelvetError::InvalidInput(_))));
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
        // The test's "server" is a bare local listener; a proxy in the
        // environment would intercept the connection and the test would hang.
        if ["HTTP_PROXY", "HTTPS_PROXY", "http_proxy", "https_proxy"]
            .iter()
            .any(|v| std::env::var_os(v).is_some_and(|p| !p.is_empty()))
        {
            eprintln!("HTTP(S)_PROXY is set; skipping the slow-sync test");
            return;
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("before"))).await.unwrap();
        let sync_cfg = crate::test_support::PlainClient::new(&url).config(false);
        let mut fut = std::pin::pin!(e.sync(sync_cfg));
        assert!(futures::poll!(fut.as_mut()).is_pending());
        // Wait until the owner is really talking to the listener. Generous: on
        // a loaded CI runner the sync thread can take seconds to connect.
        let deadline = Instant::now() + Duration::from_secs(30);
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
        let dir = std::env::temp_dir().join(format!("velvet-engine-{}", uuid::Uuid::new_v4()));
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

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_bare_engine_only_pulls_and_uploads_what_it_pulled() {
        use crate::test_support::Account;
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let acct = Account::new(&srv).await;
        let a = Engine::open_in_memory(cfg()).await.unwrap();
        a.exec(Command::AddTask(new_task("kept"))).await.unwrap();
        a.exec(Command::CreateList {
            name: "Work".into(),
        })
        .await
        .unwrap();
        a.sync(acct.config(false)).await.unwrap();
        let copy = Engine::open_in_memory_bare(cfg()).await.unwrap();
        assert_eq!(copy.local_operations_for_test().await, 0);
        let pulled = copy.sync(acct.config(true)).await.unwrap();
        assert!(!pulled.sent, "a bare engine's sync only pulls");
        assert_eq!(copy.local_operations_for_test().await, 0);
        assert_eq!(copy.snapshot().tasks, a.snapshot().tasks);
        assert_eq!(copy.snapshot().lists, a.snapshot().lists);
        assert_eq!(copy.snapshot().meta, a.snapshot().meta);
        // Uploaded elsewhere, the copy carries the same tasks and lists.
        let other = Account::new(&srv).await;
        copy.upload_to_server(other.config(false)).await.unwrap();
        let b = Engine::open_in_memory(cfg()).await.unwrap();
        b.join(other.config(false), None, None).await.unwrap();
        assert_eq!(b.snapshot().tasks, a.snapshot().tasks);
        assert_eq!(b.snapshot().lists, a.snapshot().lists);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn wipe_keep_data_rebuilds_unsynced() {
        use crate::test_support::Account;
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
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
        e.sync(Account::new(&srv).await.config(false))
            .await
            .unwrap();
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
        let other = Account::new(&srv).await.config(false);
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
                            Err(VelvetError::Storage("nope".into()))
                        }
                        // Nothing was touched, so the storage is as it was.
                        WipeStep::Rollback => Ok(true),
                        _ => Ok(false),
                    }
                }
            },
            PendingSlot::memory(),
            Journal::Memory,
        )
        .await
        .unwrap();
        e.exec(Command::AddTask(new_task("keep"))).await.unwrap();
        let Err(VelvetError::Storage(m)) = e.wipe(true).await else {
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
                    return Err(VelvetError::Storage("injected open failure".into()));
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
                PendingSlot::memory(),
                Journal::Memory,
            )
            .await
            .unwrap();
            e.exec(Command::AddTask(new_task("precious")))
                .await
                .unwrap();
            let rev = e.revision();
            let Err(VelvetError::Storage(m)) = e.wipe(keep_data).await else {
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

    /// An engine over a sqlite store whose settings say schema 4 (a newer
    /// Velvet wrote them), with one task in it.
    #[cfg(feature = "native")]
    async fn newer_schema_engine() -> (std::path::PathBuf, Engine) {
        let dir = std::env::temp_dir().join(format!("velvet-newer-{}", uuid::Uuid::new_v4()));
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        e.exec(Command::AddTask(new_task("kept"))).await.unwrap();
        close_engine(e).await;
        let storage = taskchampion::SqliteStorage::new(
            dir.clone(),
            taskchampion::storage::AccessMode::ReadWrite,
            true,
        )
        .await
        .unwrap();
        let mut replica = taskchampion::Replica::new(storage);
        let mut ops = taskchampion::Operations::new();
        let mut data = replica
            .get_task_data(crate::keys::META_UUID)
            .await
            .unwrap()
            .unwrap();
        data.update(crate::keys::SCHEMA, Some("4".into()), &mut ops);
        replica.commit_operations(ops).await.unwrap();
        drop(replica);
        let e = Engine::open_sqlite(dir.clone(), cfg()).await.unwrap();
        (dir, e)
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn newer_schema_stops() {
        let (dir, e) = newer_schema_engine().await;
        // Reads keep working.
        assert_eq!(titles_of(&e), vec!["kept".to_string()]);
        assert!(matches!(
            e.exec(Command::ExportJson).await,
            Ok(CommandOutput::Export(_))
        ));
        assert!(matches!(
            e.exec(Command::ExportTaskwarrior).await,
            Ok(CommandOutput::Export(_))
        ));
        assert!(matches!(
            e.exec(Command::PreviewTaskwarriorImport { json: "[]".into() })
                .await,
            Ok(CommandOutput::TwPreview(_))
        ));
        // Writes and syncs say the same thing.
        let stop = |r: Result<CommandOutput>| {
            assert_eq!(r.unwrap_err(), VelvetError::UpdateRequired);
        };
        stop(e.exec(Command::AddTask(new_task("no"))).await);
        stop(e.exec(Command::Undo).await);
        stop(
            e.exec(Command::ImportTaskwarrior { json: "[]".into() })
                .await,
        );
        stop(e.exec(Command::CreateList { name: "no".into() }).await);
        let cfg = SyncConfig {
            // Never reached: the refusal comes first.
            url: "http://127.0.0.1:1".into(),
            client_id: Uuid::new_v4(),
            secret: vec![1; 32],
            avoid_snapshots: false,
        };
        assert_eq!(
            e.sync(cfg.clone()).await.unwrap_err().to_string(),
            "Update Velvet to keep syncing"
        );
        assert_eq!(
            e.upload_to_server(cfg.clone()).await.unwrap_err(),
            VelvetError::UpdateRequired
        );
        assert_eq!(
            e.join(cfg.clone(), None, None).await.unwrap_err(),
            VelvetError::UpdateRequired
        );
        assert_eq!(titles_of(&e), vec!["kept".to_string()]);
        close_engine(e).await;
        let _ = std::fs::remove_dir_all(dir);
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
                        Err(VelvetError::Storage("injected open failure".into()))
                    } else {
                        Ok(taskchampion::storage::inmemory::InMemoryStorage::new())
                    }
                }
            },
            |_| async { Ok(false) },
            PendingSlot::memory(),
            Journal::Memory,
        )
        .await
        .unwrap();
        e.exec(Command::AddTask(new_task("precious")))
            .await
            .unwrap();
        let before = e.snapshot();
        let Err(VelvetError::Storage(m)) = e.wipe(true).await else {
            panic!("the wipe must fail")
        };
        assert!(m.contains("previous data restored"), "{m}");
        assert_eq!(e.snapshot().tasks, before.tasks);
        // Without keep_data there is nothing to restore, and it says so by saying nothing.
        calls.store(1, Ordering::SeqCst);
        let Err(VelvetError::Storage(m)) = e.wipe(false).await else {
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
            Err(crate::VelvetError::Storage("engine stopped".into()))
        );
    }

    #[test]
    fn local_config_has_a_zone() {
        let _ = EngineConfig::local().tz;
    }

    // ---- joining: retries after a failure at each step ----

    #[cfg(feature = "native")]
    use crate::join::{JoinMode, probe_remote};
    #[cfg(feature = "native")]
    use crate::test_support::{Account, VelvetServer};
    #[cfg(feature = "native")]
    use std::collections::BTreeSet;

    #[cfg(feature = "native")]
    async fn add(e: &Engine, title: &str) -> TaskId {
        let CommandOutput::Task(id) = e.exec(Command::AddTask(new_task(title))).await.unwrap()
        else {
            panic!()
        };
        id
    }

    #[cfg(feature = "native")]
    fn live_ids(e: &Engine) -> BTreeSet<uuid::Uuid> {
        e.snapshot()
            .tasks
            .iter()
            .filter(|(_, t)| t.status != crate::model::TaskStatus::Deleted)
            .map(|(id, _)| id.0)
            .collect()
    }

    /// An account with two tasks and a renamed My Tasks, plus a device on it.
    #[cfg(feature = "native")]
    async fn account(srv: &VelvetServer) -> (Account, Engine, Vec<TaskId>) {
        let k = Account::new(srv).await;
        let s = Engine::open_in_memory(cfg()).await.unwrap();
        s.exec(Command::RenameList {
            list: ListKey::MyTasks,
            name: "Server".into(),
        })
        .await
        .unwrap();
        let ids = vec![add(&s, "s1").await, add(&s, "s2").await];
        s.sync(k.config(false)).await.unwrap();
        (k, s, ids)
    }

    #[cfg(feature = "native")]
    /// The temp dir comes first so a `let (dir, engine)` drops the engine
    /// (closing its files) before the dir is removed.
    async fn device(sqlite: bool) -> (Option<tempfile::TempDir>, Engine) {
        if sqlite {
            let dir = tempfile::Builder::new()
                .prefix("velvet-join-")
                .tempdir()
                .unwrap();
            let engine = Engine::open_sqlite(dir.path().to_path_buf(), cfg())
                .await
                .unwrap();
            (Some(dir), engine)
        } else {
            (None, Engine::open_in_memory(cfg()).await.unwrap())
        }
    }

    #[cfg(feature = "native")]
    fn assert_clean(dir: &Option<tempfile::TempDir>) {
        if let Some(dir) = dir {
            let names: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|f| f.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                !names
                    .iter()
                    .any(|n| n.ends_with(BACKUP_SUFFIX) || n == WIPE_MARKER),
                "{names:?}"
            );
        }
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn keep_local_retry_after_failure_between_steps_converges() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        for sqlite in [false, true] {
            for stage in ["after_pull", "after_commit", "after_push"] {
                let (k, s, _) = account(&srv).await;
                let (dir, b) = device(sqlite).await;
                let mine = add(&b, "mine").await;
                b.exec(Command::RenameList {
                    list: ListKey::MyTasks,
                    name: "Mine".into(),
                })
                .await
                .unwrap();
                let own = live_ids(&b);
                let server_before = probe_remote(&k.config(false)).await.unwrap();
                let err = b
                    .join_failing_at(k.config(false), None, Some(JoinMode::KeepLocal), stage)
                    .await
                    .unwrap_err();
                let msg = err.to_string();
                assert!(
                    msg.contains("injected") && msg.contains("previous data restored"),
                    "{stage}: {msg}"
                );
                // This device is exactly as it was.
                assert_eq!(live_ids(&b), own, "{stage} sqlite={sqlite}");
                assert_eq!(b.snapshot().meta.my_tasks_name.as_deref(), Some("Mine"));
                assert_clean(&dir);
                let server_after = probe_remote(&k.config(false)).await.unwrap();
                if stage != "after_push" {
                    // Nothing of this device reached the server.
                    assert_eq!(server_after, server_before, "{stage}");
                }
                // A retry with the same arguments finishes the job (after
                // `after_push` the server already has this device's data, so
                // the retry sees nothing of its own and just syncs).
                b.join(k.config(false), None, Some(JoinMode::KeepLocal))
                    .await
                    .unwrap();
                s.sync(k.config(false)).await.unwrap();
                s.sync(k.config(false)).await.unwrap();
                assert_eq!(live_ids(&b), own, "{stage}");
                assert_eq!(live_ids(&s), BTreeSet::from([mine.0]), "{stage}");
                assert_eq!(s.snapshot().meta.my_tasks_name.as_deref(), Some("Mine"));
                assert_clean(&dir);
            }
        }
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn keep_remote_retry_converges() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        for sqlite in [false, true] {
            let (k, s, s_ids) = account(&srv).await;
            let (_dir, b) = device(sqlite).await;
            add(&b, "mine").await;
            // This device's data is only discarded once the account's is here.
            let err = b
                .join_failing_at(
                    k.config(false),
                    None,
                    Some(JoinMode::KeepRemote),
                    "after_wipe",
                )
                .await
                .unwrap_err();
            assert!(err.to_string().contains("injected"));
            assert_eq!(live_ids(&b).len(), 1);
            b.join(k.config(false), None, Some(JoinMode::KeepRemote))
                .await
                .unwrap();
            assert_eq!(live_ids(&b), s_ids.iter().map(|t| t.0).collect());
            assert_eq!(b.snapshot().meta.my_tasks_name.as_deref(), Some("Server"));
            // Retrying a join that already succeeded, with `last` not stored:
            // an edit made since is kept.
            let other = Account::new(&srv).await.client_id;
            let id = s_ids[0];
            b.exec(Command::UpdateTask {
                id,
                patch: crate::TaskPatch {
                    title: Some("edited".into()),
                    ..Default::default()
                },
            })
            .await
            .unwrap();
            b.join(k.config(false), Some(other), None).await.unwrap();
            s.sync(k.config(false)).await.unwrap();
            assert_eq!(s.snapshot().tasks[&id].title, "edited");
        }
    }

    /// How many versions the account has on the server.
    #[cfg(feature = "native")]
    async fn versions(k: &Account) -> usize {
        use taskchampion::server::GetVersionResult;
        let mut server = crate::sync::connect(&k.config(false)).await.unwrap();
        let (mut parent, mut n) = (uuid::Uuid::nil(), 0);
        while let GetVersionResult::Version { version_id, .. } =
            server.get_child_version(parent).await.unwrap()
        {
            (parent, n) = (version_id, n + 1);
        }
        n
    }

    /// A new device takes the account as it is: it pulls into an empty
    /// replica, so TaskChampion can start from the server's snapshot, and
    /// has nothing of its own to send, its default settings included.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_new_device_only_takes() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        for sqlite in [false, true] {
            let (k, s, s_ids) = account(&srv).await;
            let before = versions(&k).await;
            let (dir, b) = device(sqlite).await;
            // Settings alone are not data of its own.
            b.exec(Command::RenameList {
                list: ListKey::MyTasks,
                name: "Mine".into(),
            })
            .await
            .unwrap();
            assert!(b.join(k.config(false), None, None).await.unwrap().changed);
            assert_eq!(live_ids(&b), s_ids.iter().map(|t| t.0).collect());
            assert_eq!(b.snapshot().meta, s.snapshot().meta);
            assert_eq!(versions(&k).await, before, "sqlite={sqlite}");
            assert_clean(&dir);
            // It works as any other device from here on.
            let mine = add(&b, "from b").await;
            assert!(b.sync(k.config(false)).await.unwrap().sent);
            s.sync(k.config(false)).await.unwrap();
            assert!(live_ids(&s).contains(&mine.0));
        }
    }

    /// A deleted task is still a record of this device: it goes along.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_device_with_only_trash_keeps_it() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let (k, s, s_ids) = account(&srv).await;
        let (_dir, b) = device(true).await;
        let gone = add(&b, "gone").await;
        b.exec(Command::DeleteTask { id: gone }).await.unwrap();
        b.join(k.config(false), None, None).await.unwrap();
        assert_eq!(live_ids(&b), s_ids.iter().map(|t| t.0).collect());
        s.sync(k.config(false)).await.unwrap();
        assert!(s.snapshot().tasks.contains_key(&gone));
    }

    /// The sign-in also asks a device whose tasks are all on the server
    /// already (an older key's copy of them). "Keep the server's" then
    /// discards its unsent edits too, instead of uploading its copies.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn keep_remote_discards_edits_to_tasks_the_server_has() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        for sqlite in [false, true] {
            let (k, s, s_ids) = account(&srv).await;
            let (_dir, b) = device(sqlite).await;
            b.join(k.config(false), None, None).await.unwrap();
            let id = s_ids[0];
            let title = |e: &Engine| e.snapshot().tasks[&id].title.clone();
            let before = title(&s);
            b.exec(Command::UpdateTask {
                id,
                patch: crate::TaskPatch {
                    title: Some("old copy".into()),
                    ..Default::default()
                },
            })
            .await
            .unwrap();
            let last = Some(Uuid::new_v4());
            b.join(k.config(false), last, Some(JoinMode::KeepRemote))
                .await
                .unwrap();
            assert_eq!(title(&b), before, "sqlite={sqlite}");
            s.sync(k.config(false)).await.unwrap();
            assert_eq!(title(&s), before, "sqlite={sqlite}");
        }
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn merge_retry_after_failed_sync_step_converges() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let (k, s, s_ids) = account(&srv).await;
        let (_dir, b) = device(true).await;
        let mine = add(&b, "mine").await;
        b.exec(Command::CreateList {
            name: "Home".into(),
        })
        .await
        .unwrap();
        // The probe succeeds, the fix-up commits, then the sync step fails.
        let err = b
            .join_failing_at(k.config(false), None, Some(JoinMode::Merge), "before_sync")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("injected"));
        assert!(live_ids(&b).contains(&mine.0));
        b.join(k.config(false), None, Some(JoinMode::Merge))
            .await
            .unwrap();
        s.sync(k.config(false)).await.unwrap();
        let expect: BTreeSet<_> = s_ids.iter().map(|t| t.0).chain([mine.0]).collect();
        assert_eq!(live_ids(&b), expect);
        assert_eq!(live_ids(&s), expect);
        assert_eq!(b.snapshot().meta.my_tasks_name.as_deref(), Some("Server"));
    }

    #[cfg(feature = "native")]
    fn api(a: &Account) -> crate::account::AccountApi<crate::account::ReqwestHttp> {
        crate::account::AccountApi::new(
            a.server.clone(),
            crate::account::ReqwestHttp::new().unwrap(),
        )
    }

    #[cfg(feature = "native")]
    async fn retitle(e: &Engine, id: TaskId, title: &str) {
        e.exec(Command::UpdateTask {
            id,
            patch: crate::TaskPatch {
                title: Some(title.into()),
                ..Default::default()
            },
        })
        .await
        .unwrap();
    }

    #[cfg(feature = "native")]
    fn title(e: &Engine, id: TaskId) -> String {
        e.snapshot().tasks[&id].title.clone()
    }

    /// `modified` has one-second resolution: edits that must be ordered are
    /// a second apart.
    #[cfg(feature = "native")]
    async fn tick() {
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn rejoin_after_rotation_keeps_unsynced_edits() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let a = Account::new(&srv).await;
        let b = a.device().await;
        let ea = Engine::open_in_memory(cfg()).await.unwrap();
        let (dir, eb) = device(true).await;
        let shared = add(&ea, "shared").await;
        let other = add(&ea, "other").await;
        ea.sync(a.config(false)).await.unwrap();
        eb.sync(b.config(false)).await.unwrap();
        tick().await;
        // B, offline: an edit that never synced.
        retitle(&eb, shared, "from B").await;

        // A replaces the key: uploads to the pending id, then commits.
        let pending = api(&a).rotate_begin(&a.session, &a.password).await.unwrap();
        let new_key = crate::key::EncryptionKey::generate();
        let up = SyncConfig::session(
            &a.server,
            &a.session,
            pending,
            &new_key,
            crate::key::KeyFormat::Raw,
            false,
        );
        ea.upload_to_server(up).await.unwrap();
        let (client_id, format) = api(&a)
            .rotate_commit(&a.session, &a.password)
            .await
            .unwrap();
        assert_eq!(client_id, pending);
        let rotated = Account {
            client_id,
            key: new_key,
            format,
            ..a.clone()
        };

        // The old id was emptied on purpose: nothing goes there again.
        let e = eb.sync_own(b.config(false)).await.unwrap_err();
        assert_eq!(e, VelvetError::SignedOut);
        // B's session was revoked: it signs in again and rejoins.
        let b2 = rotated.device().await;
        let old = SyncConfig {
            client_id: a.client_id,
            ..b2.config(false)
        };
        let e = eb.sync_own(old).await.unwrap_err();
        assert_eq!(e.kind(), "sync_rejected", "{e:?}");
        let out = eb.rejoin(b2.config(false)).await.unwrap();
        assert_eq!(out.applied, 1);
        assert_eq!(title(&eb, shared), "from B");
        assert_eq!(title(&eb, other), "other");
        assert_eq!(eb.local_operations_for_test().await, 0);
        assert_clean(&dir);
        // B's edit is on the server: A gets it.
        ea.sync(rotated.config(false)).await.unwrap();
        assert_eq!(title(&ea, shared), "from B");
        assert_eq!(live_ids(&ea), live_ids(&eb));
        // And B keeps syncing normally.
        retitle(&eb, other, "later").await;
        eb.sync(b2.config(false)).await.unwrap();
        ea.sync(rotated.config(false)).await.unwrap();
        assert_eq!(title(&ea, other), "later");
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn rejoin_failure_rolls_back() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        for stage in ["after_pull", "after_commit", "after_push"] {
            let a = Account::new(&srv).await;
            let b = a.device().await;
            let ea = Engine::open_in_memory(cfg()).await.unwrap();
            let (dir, eb) = device(true).await;
            let shared = add(&ea, "shared").await;
            ea.sync(a.config(false)).await.unwrap();
            eb.sync(b.config(false)).await.unwrap();
            let a = replace_key(&ea, &a).await;
            let b = a.device().await;
            tick().await;
            retitle(&eb, shared, "from B").await;
            add(&eb, "new on B").await;
            let ids = live_ids(&eb);
            let ops = eb.local_operations_for_test().await;
            assert!(ops > 0);
            let server_before = probe_remote(&a.config(false)).await.unwrap();

            let err = eb
                .join_failing_at(
                    b.config(false),
                    Some(a.client_id),
                    Some(JoinMode::Rejoin),
                    stage,
                )
                .await
                .unwrap_err();
            let msg = err.to_string();
            assert!(
                msg.contains("injected") && msg.contains("previous data restored"),
                "{stage}: {msg}"
            );
            // B is exactly as it was, unsynced operations included.
            assert_eq!(live_ids(&eb), ids, "{stage}");
            assert_eq!(title(&eb, shared), "from B", "{stage}");
            assert_eq!(eb.local_operations_for_test().await, ops, "{stage}");
            assert_clean(&dir);
            if stage != "after_push" {
                // Nothing of B reached the server.
                let after = probe_remote(&a.config(false)).await.unwrap();
                assert_eq!(after, server_before, "{stage}");
            }

            // A retry finishes it. After `after_push` the edits are already
            // on the server, so fewer (none) count as applied.
            let out = eb.rejoin(b.config(false)).await.unwrap();
            let expect = if stage == "after_push" { 0 } else { 2 };
            assert_eq!(out.applied, expect, "{stage}");
            assert_eq!(eb.local_operations_for_test().await, 0, "{stage}");
            ea.sync(a.config(false)).await.unwrap();
            for e in [&ea, &eb] {
                assert_eq!(live_ids(e), ids, "{stage}");
                assert_eq!(title(e, shared), "from B", "{stage}");
                // No duplicates.
                let snap = e.snapshot();
                let copies = snap
                    .tasks
                    .values()
                    .filter(|t| t.title == "new on B")
                    .count();
                assert_eq!(copies, 1, "{stage}");
                assert_eq!(snap.tasks.len(), 2, "{stage}");
            }
        }
    }

    /// Rejoin replays onto the same tasks only: an account holding none of
    /// the tasks this device synced (another account, or one deleted and
    /// recreated) is refused, and the replica stays as it was.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn rejoin_refuses_an_account_with_other_tasks() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let mine = Account::new(&srv).await;
        let (dir, e) = device(true).await;
        let synced = add(&e, "synced").await;
        e.sync(mine.config(false)).await.unwrap();
        tick().await;
        // Offline: an edit and a new task.
        retitle(&e, synced, "edited").await;
        add(&e, "offline").await;
        let ids = live_ids(&e);
        let ops = e.local_operations_for_test().await;
        assert!(ops > 0);

        let other = Account::new(&srv).await;
        let o = Engine::open_in_memory(cfg()).await.unwrap();
        add(&o, "someone else's").await;
        o.sync(other.config(false)).await.unwrap();
        let server_before = probe_remote(&other.config(false)).await.unwrap();

        for refused in [
            e.rejoin(other.config(false)).await.unwrap_err(),
            e.join(other.config(false), None, Some(JoinMode::Rejoin))
                .await
                .unwrap_err(),
        ] {
            assert!(crate::rejoin::is_other_tasks(&refused), "{refused:?}");
            assert_eq!(live_ids(&e), ids);
            assert_eq!(title(&e, synced), "edited");
            assert_eq!(e.local_operations_for_test().await, ops);
            assert_clean(&dir);
        }
        assert_eq!(
            probe_remote(&other.config(false)).await.unwrap(),
            server_before
        );
        // Still syncs its own account, the edits included.
        e.sync(mine.config(false)).await.unwrap();
        assert_eq!(e.local_operations_for_test().await, 0);

        // A device with no synced task (only offline ones) rejoins.
        let (_d2, fresh) = device(true).await;
        let new = add(&fresh, "new here").await;
        fresh.rejoin(other.config(false)).await.unwrap();
        assert!(live_ids(&fresh).contains(&new.0));
        assert_eq!(live_ids(&fresh).len(), 2);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn history_mismatch_then_rejoin() {
        use crate::test_support::spawn_velvet_server;
        let (Some(s1), Some(s2)) = (spawn_velvet_server(), spawn_velvet_server()) else {
            return;
        };
        let a = Account::new(&s1).await;
        let b = a.device().await;
        let ea = Engine::open_in_memory(cfg()).await.unwrap();
        let (dir, eb) = device(true).await;
        let by_b = add(&ea, "B edits").await;
        let by_a = add(&ea, "A edits").await;
        let gone = add(&ea, "gone").await;
        ea.sync(a.config(false)).await.unwrap();
        eb.sync(b.config(false)).await.unwrap();
        ea.exec(Command::DeleteTask { id: gone }).await.unwrap();
        ea.sync(a.config(false)).await.unwrap();
        eb.sync(b.config(false)).await.unwrap();
        assert!(!live_ids(&eb).contains(&gone.0));
        tick().await;
        retitle(&eb, by_b, "from B").await; // offline
        tick().await;
        retitle(&ea, by_a, "from A").await; // newer, then A moves

        // A's move flow: upload to an account with the same key on server 2.
        let a2 = a.on(&s2).await;
        ea.upload_to_server(a2.config(false)).await.unwrap();

        let b2 = a2.device().await;
        let err = eb.sync(b2.config(false)).await.unwrap_err();
        assert!(matches!(err, VelvetError::HistoryMismatch(_)), "{err:?}");
        let out = eb
            .join(b2.config(false), Some(a.client_id), Some(JoinMode::Rejoin))
            .await
            .unwrap();
        assert!(!out.sent);
        assert_eq!(title(&eb, by_b), "from B");
        assert_eq!(title(&eb, by_a), "from A");
        let expect = BTreeSet::from([by_a.0, by_b.0]);
        assert_eq!(live_ids(&eb), expect);
        assert_clean(&dir);
        ea.sync(a2.config(false)).await.unwrap();
        assert_eq!(title(&ea, by_b), "from B");
        assert_eq!(title(&ea, by_a), "from A");
        // No delete came back.
        assert_eq!(live_ids(&ea), expect);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn pending_upload_survives_a_new_session() {
        use crate::sync::ServerUrl;
        use crate::test_support::{Fault, fault_proxy, spawn_velvet_server};
        let (Some(s1), Some(s2)) = (spawn_velvet_server(), spawn_velvet_server()) else {
            return;
        };
        let a = Account::new(&s1).await;
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        add(&e, "one").await;
        add(&e, "two").await;
        e.sync(a.config(false)).await.unwrap();

        // An empty account on server 2, behind a proxy that fails uploads.
        let target = Account::new(&s2).await;
        let proxy = fault_proxy(&s2.url);
        let via_proxy = ServerUrl::parse(&proxy.url).unwrap();
        let via = |acct: &Account| {
            SyncConfig::session(
                &via_proxy,
                &acct.session,
                acct.client_id,
                &acct.key,
                acct.format,
                false,
            )
        };
        proxy.fail("add-version", Fault::Refuse);
        e.upload_to_server(via(&target)).await.unwrap_err();
        let marker = e.pending_upload().await.unwrap().unwrap();
        assert_eq!(marker, via_proxy.as_str());
        assert!(!marker.contains(target.session.as_str()));

        // A new sign-in: a new token.
        let again = target.device().await;
        assert_ne!(again.session, target.session);
        // Elsewhere is refused, and the message holds no token.
        let err = e.sync(a.config(false)).await.unwrap_err();
        assert!(matches!(err, VelvetError::UploadPending(_)), "{err:?}");
        let msg = err.to_string();
        assert!(!msg.contains(target.session.as_str()), "{msg}");
        assert!(!msg.contains("/s/"), "{msg}");
        // The new session's URL is the same pending server: the upload
        // finishes there.
        proxy.heal();
        e.sync(via(&again)).await.unwrap();
        assert_eq!(e.pending_upload().await.unwrap(), None);
        let f = Engine::open_in_memory(cfg()).await.unwrap();
        f.sync(again.config(false)).await.unwrap();
        assert_eq!(live_ids(&f), live_ids(&e));
        assert_eq!(live_ids(&f).len(), 2);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn clear_empties_the_replica_and_the_pending_upload() {
        use crate::test_support::{Fault, fault_proxy, spawn_velvet_server};
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        for sqlite in [false, true] {
            let (dir, e) = device(sqlite).await;
            add(&e, "one").await;
            add(&e, "two").await;
            // An upload to an empty account that fails after the rebuild:
            // the marker is set.
            let target = Account::new(&srv).await;
            let proxy = fault_proxy(&srv.url);
            let via = crate::sync::ServerUrl::parse(&proxy.url).unwrap();
            proxy.fail("add-version", Fault::Refuse);
            let up = SyncConfig::session(
                &via,
                &target.session,
                target.client_id,
                &target.key,
                target.format,
                false,
            );
            e.upload_to_server(up).await.unwrap_err();
            assert!(e.pending_upload().await.unwrap().is_some());
            let before = e.revision();
            e.clear().await.unwrap();
            assert!(e.snapshot().tasks.is_empty(), "sqlite: {sqlite}");
            assert_eq!(e.pending_upload().await.unwrap(), None, "sqlite: {sqlite}");
            assert!(e.revision() > before, "sqlite: {sqlite}");
            assert_clean(&dir);
            // Still usable, and the marker stays gone after a reopen.
            add(&e, "again").await;
            assert_eq!(e.snapshot().tasks.len(), 1);
            if let Some(dir) = &dir {
                close_engine(e).await;
                let e = Engine::open_sqlite(dir.path().to_path_buf(), cfg())
                    .await
                    .unwrap();
                assert_eq!(e.pending_upload().await.unwrap(), None);
                assert_eq!(e.snapshot().tasks.len(), 1);
                close_engine(e).await;
            }
        }
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn rejoin_refuses_an_empty_account_or_a_pending_upload() {
        use crate::test_support::{Fault, fault_proxy, spawn_velvet_server};
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let a = Account::new(&srv).await;
        let (dir, e) = device(true).await;
        add(&e, "one").await;
        e.sync(a.config(false)).await.unwrap();
        let ids = live_ids(&e);
        // Rejoining an account with no tasks would drop this device's.
        let empty = Account::new(&srv).await;
        let err = e.rejoin(empty.config(false)).await.unwrap_err();
        assert_eq!(
            err,
            VelvetError::InvalidInput(
                "this server has no tasks for your account: upload this device's tasks instead"
                    .into()
            )
        );
        assert_eq!(live_ids(&e), ids);

        // An unfinished upload to the empty account, through a proxy.
        let proxy = fault_proxy(&srv.url);
        let via_proxy = crate::sync::ServerUrl::parse(&proxy.url).unwrap();
        let to_empty = SyncConfig::session(
            &via_proxy,
            &empty.session,
            empty.client_id,
            &empty.key,
            empty.format,
            false,
        );
        proxy.fail("add-version", Fault::Refuse);
        e.upload_to_server(to_empty.clone()).await.unwrap_err();
        let marker = e.pending_upload().await.unwrap();
        assert_eq!(marker.as_deref(), Some(via_proxy.as_str()));
        let ops = e.local_operations_for_test().await;
        // Rejoin is refused anywhere, the pending server included; nothing
        // changes.
        for to in [to_empty, a.config(false)] {
            let err = e.rejoin(to.clone()).await.unwrap_err();
            assert_eq!(err, VelvetError::UploadPending(via_proxy.as_str().into()));
            let err = e
                .join(to, Some(a.client_id), Some(JoinMode::Rejoin))
                .await
                .unwrap_err();
            assert_eq!(err, VelvetError::UploadPending(via_proxy.as_str().into()));
            assert_eq!(e.pending_upload().await.unwrap(), marker);
            assert_eq!(live_ids(&e), ids);
            assert_eq!(e.local_operations_for_test().await, ops);
        }
        assert_clean(&dir);
    }

    /// The replica of a pending upload is a rebuild: replaying it would
    /// recreate, overwrite and revive. Rejoin must leave the server alone.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn rejoin_with_a_pending_upload_leaves_other_devices_edits_alone() {
        use crate::test_support::{Fault, fault_proxy, spawn_velvet_server};
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let a = Account::new(&srv).await;
        let d = Engine::open_in_memory(cfg()).await.unwrap();
        let (_dir, e) = device(true).await;
        let edited = add(&d, "edited").await;
        let deleted = add(&d, "deleted").await;
        d.sync(a.config(false)).await.unwrap();
        e.sync(a.device().await.config(false)).await.unwrap();
        // This device starts an upload that doesn't finish.
        let empty = Account::new(&srv).await;
        let proxy = fault_proxy(&srv.url);
        let to_empty = SyncConfig::session(
            &crate::sync::ServerUrl::parse(&proxy.url).unwrap(),
            &empty.session,
            empty.client_id,
            &empty.key,
            empty.format,
            false,
        );
        proxy.fail("add-version", Fault::Refuse);
        e.upload_to_server(to_empty).await.unwrap_err();
        // Meanwhile another device edits and deletes on the account.
        tick().await;
        retitle(&d, edited, "newer elsewhere").await;
        d.exec(Command::DeleteTask { id: deleted }).await.unwrap();
        d.sync(a.config(false)).await.unwrap();
        let server = probe_remote(&a.config(false)).await.unwrap();

        let err = e.rejoin(a.config(false)).await.unwrap_err();
        assert!(matches!(err, VelvetError::UploadPending(_)), "{err:?}");
        assert_eq!(probe_remote(&a.config(false)).await.unwrap(), server);
        d.sync(a.config(false)).await.unwrap();
        assert_eq!(title(&d, edited), "newer elsewhere");
        assert_eq!(live_ids(&d), BTreeSet::from([edited.0]));
        assert!(e.pending_upload().await.unwrap().is_some());
    }

    // ---- a server that lost what was synced ----

    /// An account whose server was restored to before its key was replaced:
    /// `a` and `c` have the new key, `b` is on the restored server with the old
    /// one and wrote to it since.
    #[cfg(feature = "native")]
    struct RestoredKey {
        _srv: (VelvetServer, VelvetServer, Option<tempfile::TempDir>),
        /// The account on the restored server, under the old key.
        old: Account,
        /// What `a` and `c` have.
        new: Account,
        a: Engine,
        b: Engine,
        c: Engine,
    }

    #[cfg(feature = "native")]
    async fn restored_key() -> Option<RestoredKey> {
        let mut srv = crate::test_support::spawn_velvet_server()?;
        let k = Account::new(&srv).await;
        let (dir_a, a) = device(true).await;
        let b = Engine::open_in_memory(cfg()).await.unwrap();
        let c = Engine::open_in_memory(cfg()).await.unwrap();
        let gone = add(&a, "T1").await;
        let both = add(&a, "T2").await;
        a.sync(k.config(false)).await.unwrap();
        b.sync(k.config(false)).await.unwrap();
        let backup = srv.backup();
        // Has the account as it is now, and gets the tasks as of now.
        let mut restored = crate::test_support::spawn_velvet_server_with_accounts_of(&srv)?;
        restored.restore(&backup);

        a.exec(Command::DeleteTask { id: gone }).await.unwrap();
        let new = replace_key(&a, &k).await;
        // `c` joins only now.
        c.join(new.config(false), None, None).await.unwrap();
        retitle(&a, both, "T2 by a").await;
        add(&a, "T3").await;
        a.sync(new.config(false)).await.unwrap();
        add(&c, "from c").await;
        c.sync(new.config(false)).await.unwrap();

        let old = k.moved_to(&restored);
        tick().await;
        retitle(&b, both, "T2 by b").await;
        add(&b, "from b").await;
        b.sync_own(old.config(false)).await.unwrap();
        let new = new.moved_to(&restored);
        let _srv = (srv, restored, dir_a);
        Some(RestoredKey {
            _srv,
            old,
            new,
            a,
            b,
            c,
        })
    }

    /// Replaces the key of `k` on `e`.
    #[cfg(feature = "native")]
    async fn replace_key(e: &Engine, k: &Account) -> Account {
        let cfg = k.config(false);
        let p = crate::rotation::prepare(e, &api(k), &k.session, &k.password, &cfg).await;
        let p = p.unwrap().pending;
        let done = api(k).rotate_commit(&k.session, &k.password).await;
        let (client_id, format) = done.unwrap();
        let new = Account {
            client_id,
            key: p.key,
            format,
            ..k.clone()
        };
        e.rejoin(new.config(false)).await.unwrap();
        new
    }

    /// Signs in with the password, as an app does: puts the account back when
    /// the server has it as it was before this device's key, then joins.
    #[cfg(feature = "native")]
    async fn signs_in(e: &Engine, has: &Account) -> Result<Account> {
        let signed = has.device().await;
        let me = api(&signed).me(&signed.session).await?;
        let mut now = Account {
            client_id: me.client_id,
            ..signed
        };
        if me.client_id != has.client_id && e.knows_account(me.client_id).await? {
            let (api, cfg) = (api(&now), now.config(false));
            let done = crate::rotation::put_back(
                e,
                &api,
                &now.session,
                &now.password,
                &cfg,
                has.client_id,
            )
            .await?;
            (now.client_id, now.format) = done;
        }
        e.join(now.config(false), Some(has.client_id), None).await?;
        Ok(now)
    }

    #[cfg(feature = "native")]
    fn live_titles(e: &Engine) -> Vec<String> {
        let all = e.snapshot();
        let live = all.tasks.values();
        let live = live.filter(|t| t.status != crate::model::TaskStatus::Deleted);
        let mut titles: Vec<_> = live.map(|t| t.title.clone()).collect();
        titles.sort();
        titles
    }

    /// The account goes on under the new key, with everything from both sides,
    /// whoever comes back first and in whichever way.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_restore_to_before_a_new_key() {
        for (c_first, b_rejoins) in [(false, true), (true, false)] {
            let Some(RestoredKey {
                _srv,
                old,
                new,
                a,
                b,
                c,
            }) = restored_key().await
            else {
                return;
            };
            // Never had the newer key, so it can't tell, and nothing happens.
            assert!(!b.knows_account(new.client_id).await.unwrap());
            for e in [&a, &c] {
                assert!(e.knows_account(old.client_id).await.unwrap());
            }
            let (first, then) = if c_first { (&c, &a) } else { (&a, &c) };
            let now = signs_in(first, &new).await.unwrap();
            assert!(![old.client_id, new.client_id].contains(&now.client_id));
            // The next one finds it done.
            assert_eq!(signs_in(then, &new).await.unwrap().client_id, now.client_id);
            // Signed out by it, and has to enter the current key.
            let e = b.sync_own(old.config(false)).await.unwrap_err();
            assert_eq!(e, VelvetError::SignedOut);
            let with_new = now.device().await.config(false);
            match b_rejoins {
                true => assert!(b.rejoin(with_new.clone()).await.unwrap().applied > 0),
                false => {
                    let last = Some(old.client_id);
                    assert!(!b.check_join(with_new.clone(), last).await.unwrap().ask);
                    b.join(with_new.clone(), last, None).await.unwrap();
                }
            }
            for e in [&a, &c, &b] {
                e.sync_own(with_new.clone()).await.unwrap();
            }
            a.sync_own(with_new.clone()).await.unwrap();
            let n = Engine::open_in_memory(cfg()).await.unwrap();
            n.join(with_new, None, None).await.unwrap();
            for e in [&a, &b, &c, &n] {
                assert_eq!(live_titles(e), ["T2 by b", "T3", "from b", "from c"]);
            }
        }
    }

    /// The next key change is a normal one: what is missing then was deleted.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_new_key_after_a_restore_is_a_normal_one() {
        let Some(RestoredKey {
            _srv, new, a, c, ..
        }) = restored_key().await
        else {
            return;
        };
        let now = signs_in(&a, &new).await.unwrap();
        signs_in(&c, &new).await.unwrap();
        a.sync_own(now.config(false)).await.unwrap();
        let t3 = a
            .snapshot()
            .tasks
            .values()
            .find(|t| t.title == "T3")
            .unwrap()
            .id;
        a.exec(Command::DeleteTask { id: t3 }).await.unwrap();
        let next = replace_key(&a, &now).await;
        c.rejoin(next.device().await.config(false)).await.unwrap();
        assert_eq!(live_titles(&c), live_titles(&a));
        assert!(!live_titles(&c).contains(&"T3".to_string()));
    }

    /// Stopped at each step, by a failure or for good: signing in again ends it.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_put_back_that_stops_starts_over() {
        use crate::test_support::{Fault, fault_proxy};
        for (route, fault) in [
            ("rotate/begin", Fault::Refuse),
            ("add-version", Fault::Refuse),
            ("rotate/commit", Fault::Refuse),
            ("rotate/commit", Fault::LoseReply),
        ] {
            let Some(RestoredKey {
                _srv,
                old,
                new,
                a,
                b,
                ..
            }) = restored_key().await
            else {
                return;
            };
            let before = live_titles(&a);
            let proxy = fault_proxy(&_srv.1.url);
            proxy.fail(route, fault);
            let through = Account {
                server: crate::sync::ServerUrl::parse(&proxy.url).unwrap(),
                ..new.clone()
            };
            let first = signs_in(&a, &through).await;
            assert_eq!(first.is_ok(), matches!(fault, Fault::LoseReply), "{route}");
            assert_eq!(live_titles(&a), before);
            if first.is_err() {
                // The other device isn't held up.
                b.sync_own(old.config(false)).await.unwrap();
            }
            proxy.heal();
            let now = signs_in(&a, first.as_ref().unwrap_or(&new)).await.unwrap();
            b.rejoin(now.device().await.config(false)).await.unwrap();
            a.sync_own(now.config(false)).await.unwrap();
            assert_eq!(live_titles(&a), live_titles(&b), "{route}");
            assert_eq!(live_titles(&a), ["T2 by b", "T3", "from b"], "{route}");
        }
    }

    /// Two devices put it back at once: the later one goes through, and the
    /// other combines when it signs in again.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn two_devices_put_it_back_at_once() {
        let Some(RestoredKey {
            _srv,
            old,
            new,
            a,
            c,
            ..
        }) = restored_key().await
        else {
            return;
        };
        let (at_a, at_c) = (old.device().await, old.device().await);
        let begun = api(&at_a).rotate_begin(&at_a.session, &old.password).await;
        let up = |id| {
            SyncConfig::session(
                &new.server,
                &at_a.session,
                id,
                &new.key,
                crate::key::KeyFormat::Raw,
                false,
            )
        };
        let begun = begun.unwrap();
        a.upload_copy(up(begun), vec![new.client_id], true)
            .await
            .unwrap();
        // The other one begins before this one commits.
        let theirs = api(&at_c).rotate_begin(&at_c.session, &old.password).await;
        theirs.unwrap();
        let e = a.upload_copy(up(begun), vec![new.client_id], true).await;
        assert_eq!(e.unwrap_err().kind(), "sync_rejected");
        let pending = crate::rotation::PendingKey {
            client_id: begun,
            old_client_id: old.client_id,
            key: new.key.clone(),
        };
        let lost =
            crate::rotation::commit(&api(&at_a), &at_a.session, &old.password, &pending).await;
        assert!(
            matches!(lost, crate::rotation::Committed::Dropped(_)),
            "{lost:?}"
        );
        // Still there: the first one's failure didn't drop it.
        let e = api(&at_c).rotate_commit(&at_c.session, &old.password).await;
        assert!(format!("{:?}", e.unwrap_err()).contains("rotation_incomplete"));
        let now = signs_in(&c, &new).await.unwrap();
        signs_in(&a, &new).await.unwrap();
        c.sync_own(now.config(false)).await.unwrap();
        assert_eq!(live_titles(&a), live_titles(&c));
        assert_eq!(live_titles(&a), ["T2 by a", "T3", "from c"]);
    }

    /// Truly at once: the one that fails doesn't take the other one down.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn two_devices_sign_in_at_the_same_moment() {
        for _ in 0..3 {
            let Some(RestoredKey {
                _srv, new, a, c, ..
            }) = restored_key().await
            else {
                return;
            };
            let (at_a, at_c) = futures::join!(signs_in(&a, &new), signs_in(&c, &new));
            assert!(
                at_a.is_ok() || at_c.is_ok(),
                "{:?} {:?}",
                at_a.err(),
                at_c.err()
            );
            // The other one signs in again.
            let now = match (at_a, at_c) {
                (Ok(now), Ok(_)) => now,
                (Ok(_), Err(_)) => signs_in(&c, &new).await.unwrap(),
                (Err(_), _) => signs_in(&a, &new).await.unwrap(),
            };
            for e in [&a, &c, &a] {
                e.sync_own(now.config(false)).await.unwrap();
            }
            assert_eq!(live_titles(&a), live_titles(&c));
            assert_eq!(live_titles(&a), ["T2 by a", "T3", "from c"]);
        }
    }

    /// Without its journal, a device reads the versions again after a sync.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_lost_journal_is_read_again() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let k = Account::new(&srv).await;
        let (dir, a) = device(true).await;
        let path = dir.as_ref().unwrap().path().to_path_buf();
        for n in 0..5 {
            add(&a, &format!("T{n}")).await;
            a.sync(k.config(false)).await.unwrap();
        }
        let thread = a.take_thread_for_test();
        drop(a);
        thread.unwrap().join().unwrap();
        std::fs::remove_file(path.join(JOURNAL_FILE)).unwrap();
        let a = Engine::open_sqlite(path.clone(), cfg()).await.unwrap();
        assert!(!a.knows_account(k.client_id).await.unwrap());
        a.sync(k.config(false)).await.unwrap();
        a.finish_reading(Duration::from_secs(10)).await;
        assert!(a.knows_account(k.client_id).await.unwrap());
        let read = std::fs::read_to_string(path.join(JOURNAL_FILE)).unwrap();
        assert!(read.contains(&uuid::Uuid::nil().to_string()), "{read}");
    }

    /// Over the real server and every native storage; the cases are in
    /// `store::restore_tests`.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn sync_own_puts_back_what_the_server_lost() {
        for sqlite in [false, true] {
            for emptied in [false, true] {
                let Some(mut srv) = crate::test_support::spawn_velvet_server() else {
                    return;
                };
                let k = Account::new(&srv).await;
                let (dir_a, a) = device(sqlite).await;
                let (_dir_b, b) = device(sqlite).await;
                add(&a, "T1").await;
                a.sync(k.config(false)).await.unwrap();
                let backup = srv.backup();
                add(&a, "T2").await;
                a.sync(k.config(false)).await.unwrap();
                b.sync(k.config(false)).await.unwrap();
                add(&a, "T3").await;
                srv.restore(if emptied { &[] } else { &backup });

                // An ordinary sync refuses and changes nothing.
                let e = b.sync(k.config(false)).await.unwrap_err();
                let kind = ["history_mismatch", "unknown_account"][usize::from(emptied)];
                assert_eq!(e.kind(), kind);
                // Opened again in between: what it knows is on the disk.
                let b = match &_dir_b {
                    Some(dir) => {
                        let thread = b.take_thread_for_test();
                        drop(b);
                        thread.unwrap().join().unwrap();
                        assert!(dir.path().join(JOURNAL_FILE).exists());
                        Engine::open_sqlite(dir.path().to_path_buf(), cfg())
                            .await
                            .unwrap()
                    }
                    None => b,
                };
                let out = b.sync_own(k.config(false)).await.unwrap();
                assert_eq!((out.put_back, out.sent), (1 + usize::from(emptied), true));
                // As a device that signed in again: nothing is asked.
                let check = a.check_join(k.config(false), Some(k.client_id)).await;
                assert!(!check.unwrap().ask);
                let out = a.join(k.config(false), Some(k.client_id), None).await;
                assert_eq!(out.unwrap().put_back, 1);
                assert_eq!(b.sync_own(k.config(false)).await.unwrap().put_back, 0);
                assert_eq!(live_ids(&a), live_ids(&b));
                assert_eq!(live_ids(&a).len(), 3);
                assert_clean(&dir_a);
                // A new device gets it all.
                let c = Engine::open_in_memory(cfg()).await.unwrap();
                c.join(k.config(false), None, None).await.unwrap();
                assert_eq!(live_ids(&c), live_ids(&a));
            }
        }
    }

    /// An account that was deleted, or got a new key, isn't filled again: its
    /// devices are signed out, or it has another client id, and that asks.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn an_account_emptied_on_purpose_stays_empty() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let k = Account::new(&srv).await;
        let a = Engine::open_in_memory(cfg()).await.unwrap();
        add(&a, "T1").await;
        a.sync(k.config(false)).await.unwrap();
        srv.admin(&["delete", &k.email, "--yes"]);
        let e = a.sync_own(k.config(false)).await.unwrap_err();
        assert_eq!(e, VelvetError::SignedOut);
        // The same address again is another account: with tasks of its own it
        // is a question.
        let again = k.on(&srv).await;
        assert_ne!(again.client_id, k.client_id);
        let other = Engine::open_in_memory(cfg()).await.unwrap();
        add(&other, "other").await;
        other.sync(again.config(false)).await.unwrap();
        let check = a.check_join(again.config(false), Some(k.client_id)).await;
        assert!(check.unwrap().ask);
        let out = a.join(again.config(false), Some(k.client_id), None).await;
        assert_eq!(out, Err(VelvetError::InvalidInput(CHOOSE_JOIN.into())));
    }

    /// A replica that starts over leaves no journal of the old one behind.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_wipe_starts_a_new_journal() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let k = Account::new(&srv).await;
        let (dir, a) = device(true).await;
        let journal = dir.as_ref().unwrap().path().join(JOURNAL_FILE);
        add(&a, "T1").await;
        a.sync(k.config(false)).await.unwrap();
        assert!(std::fs::metadata(&journal).unwrap().len() > 0);
        a.clear().await.unwrap();
        assert!(!journal.exists());
        a.sync(k.config(false)).await.unwrap();
        assert_eq!(live_ids(&a).len(), 1);
        assert!(journal.exists());
        assert!(sqlite_data_files().contains(&JOURNAL_FILE.to_string()));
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
                nag: None,
                priority: None,
                tags: vec![],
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

    /// The journal in IndexedDB: kept when the page is opened again, added to,
    /// and gone with the tasks.
    #[wasm_bindgen_test]
    async fn the_journal_is_kept_in_indexeddb() {
        use crate::store::journal::{Entry, Slot};
        let name = format!("velvet-journal-{}", uuid::Uuid::new_v4());
        // The version `n + 1`, which goes on from `n`.
        let entry = |n: u128| {
            let id = uuid::Uuid::from_u128;
            Entry::new(None, id(n), vec![id(n + 1)], std::iter::empty())
        };
        for n in 0..3 {
            Slot::Idb(name.clone()).add(&[entry(n)]).await.unwrap();
        }
        let read = Slot::Idb(name.clone()).read().await.unwrap();
        assert_eq!(read, [entry(0), entry(1), entry(2)]);
        // Many are put together, without losing a version.
        let slot = Slot::Idb(name.clone());
        let many: Vec<_> = (3..503).map(entry).collect();
        slot.add(&many).await.unwrap();
        let read = slot.read().await.unwrap();
        assert_eq!((read.len(), read[0].versions.len()), (1, 503));
        slot.clear().await.unwrap();
        assert!(Slot::Idb(name).read().await.unwrap().is_empty());
    }

    async fn indexeddb_with_tasks(name: &str, titles: &[&str]) {
        let e = Engine::open_indexeddb(name, EngineConfig { tz: chrono_tz::UTC })
            .await
            .unwrap();
        for t in titles {
            e.exec(Command::AddTask(NewTask {
                list: crate::ListKey::MyTasks,
                parent: None,
                title: (*t).into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
                nag: None,
                priority: None,
                tags: vec![],
            }))
            .await
            .unwrap();
        }
    }

    async fn indexeddb_titles(name: &str) -> Vec<String> {
        let e = Engine::open_indexeddb(name, EngineConfig { tz: chrono_tz::UTC })
            .await
            .unwrap();
        let mut v: Vec<_> = e
            .snapshot()
            .tasks
            .values()
            .map(|t| t.title.clone())
            .collect();
        v.sort();
        v
    }

    #[wasm_bindgen_test]
    async fn interrupted_indexeddb_wipe_is_restored_at_open() {
        let name = format!("prio-wipe-crash-{}", uuid::Uuid::new_v4());
        indexeddb_with_tasks(&name, &["a", "b"]).await;
        // The wipe starts (backup written, main cleared) and the tab closes.
        idb_wipe::begin(&name).await.unwrap();
        // A second wipe must refuse while the first is unfinished.
        assert!(idb_wipe::begin(&name).await.is_err());
        // The next open puts the data back.
        assert_eq!(indexeddb_titles(&name).await, ["a", "b"]);
        // And the backup is gone: a new wipe can start.
        idb_wipe::begin(&name).await.unwrap();
        idb_wipe::rollback(&name).await.unwrap();
        assert_eq!(indexeddb_titles(&name).await, ["a", "b"]);
    }

    #[wasm_bindgen_test]
    async fn committed_indexeddb_wipe_is_not_restored() {
        let name = format!("prio-wipe-commit-{}", uuid::Uuid::new_v4());
        indexeddb_with_tasks(&name, &["a", "b"]).await;
        idb_wipe::begin(&name).await.unwrap();
        idb_wipe::commit(&name).await.unwrap();
        assert!(indexeddb_titles(&name).await.is_empty());
    }
}
