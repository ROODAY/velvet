//! A transparent wrapper around the replica's storage that can read the
//! unsynced operations out of it, through public TaskChampion APIs only.
//!
//! `Replica` owns its storage and has no method that returns the unsynced
//! operations. It does count them (`Replica::num_local_operations`), and the
//! count goes through a storage transaction. So the store arms [`Want`], asks
//! for the count, and the transaction copies the operations it reads out.
//! The same code works on SQLite, IndexedDB and memory.

use crate::keys::META_UUID;
use async_trait::async_trait;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use taskchampion::Operation;
use taskchampion::server::VersionId;
use taskchampion::storage::{Storage, StorageTxn, TaskMap};
use uuid::Uuid;

/// How many sent operations [`TapTxn::sync_complete`] takes out one by one.
pub(crate) const REMOVE_AT_MOST: usize = 50;

type TcResult<T> = std::result::Result<T, taskchampion::Error>;

/// What the store wants from the next transaction.
#[derive(Debug, Default)]
pub(crate) enum Want {
    #[default]
    Off,
    /// Copy the unsynced operations out of the next read.
    Armed,
    Got(Vec<Operation>),
}

pub(crate) type Shared = Arc<Mutex<Want>>;

/// What the storage saw, for the store.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    /// The last sync to get to its end had nothing to send and pulled
    /// nothing (see [`TapTxn::sync_complete`]).
    pub(crate) idle_sync: AtomicBool,
    /// Set for a sync that takes an account's data in place of this device's
    /// settings (see [`TapTxn::drop_settings`]).
    pub(crate) drops_settings: AtomicBool,
    /// That sync was refused: there was more here than the settings.
    pub(crate) holds_more: AtomicBool,
    /// How often every record was read, and a sync was finished.
    #[cfg(test)]
    pub(crate) full_reads: AtomicUsize,
    #[cfg(test)]
    pub(crate) sync_completes: AtomicUsize,
}

/// Wraps any storage; every call is delegated unchanged, except for two things
/// Velvet never reads, which aren't kept: the operations of earlier syncs (see
/// [`TapTxn::sync_complete`]) and the working set (see
/// [`TapTxn::get_working_set`]).
pub struct Tap<S: Storage> {
    inner: S,
    want: Shared,
    seen: Arc<Seen>,
}

impl<S: Storage> Tap<S> {
    pub(crate) fn new(inner: S) -> (Tap<S>, Shared, Arc<Seen>) {
        let want = Shared::default();
        let seen = Arc::<Seen>::default();
        (
            Tap {
                inner,
                want: want.clone(),
                seen: seen.clone(),
            },
            want,
            seen,
        )
    }
}

#[async_trait]
impl<S: Storage> Storage for Tap<S> {
    async fn txn<'a>(&'a mut self) -> TcResult<Box<dyn StorageTxn + Send + 'a>> {
        let inner = self.inner.txn().await?;
        Ok(Box::new(TapTxn {
            inner,
            want: self.want.clone(),
            seen: self.seen.clone(),
            wrote: false,
            all_synced: false,
            held: Vec::new(),
            rebuilds_working_set: false,
        }))
    }
}

struct TapTxn<'a> {
    inner: Box<dyn StorageTxn + Send + 'a>,
    want: Shared,
    seen: Arc<Seen>,
    /// This transaction changed a task, an operation or the base version.
    wrote: bool,
    /// It read the unsynced operations and there were none.
    all_synced: bool,
    /// Operations added and not passed on yet. The ones a sync pulled are
    /// added just before [`TapTxn::sync_complete`], which drops them; anything
    /// that looks at the operations, and the commit, passes them on.
    held: Vec<Operation>,
    /// It read the working set, so it is rebuilding it.
    rebuilds_working_set: bool,
}

impl TapTxn<'_> {
    fn armed(&self) -> bool {
        matches!(
            *self.want.lock().unwrap_or_else(|e| e.into_inner()),
            Want::Armed
        )
    }

    fn keep(&self, ops: &[Operation]) {
        let mut want = self.want.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*want, Want::Armed) {
            *want = Want::Got(ops.to_vec());
        }
    }

    /// Takes out the settings record of a replica that never synced, with its
    /// operations, so that TaskChampion finds it empty and starts from the
    /// server's snapshot. In the sync's own transaction: a sync that fails
    /// puts them back, and another process can't add anything in between.
    async fn drop_settings(&mut self) -> TcResult<()> {
        let ops = self.inner.unsynced_operations().await?;
        let of_settings = |op: &Operation| match op {
            Operation::Create { uuid }
            | Operation::Delete { uuid, .. }
            | Operation::Update { uuid, .. } => *uuid == META_UUID,
            Operation::UndoPoint => true,
        };
        if !self.inner.base_version().await?.is_nil()
            || !ops.iter().all(of_settings)
            || self
                .inner
                .all_task_uuids()
                .await?
                .iter()
                .any(|u| *u != META_UUID)
        {
            self.seen.holds_more.store(true, Ordering::Relaxed);
            return Err(taskchampion::Error::Database(
                "this device holds more than its settings".into(),
            ));
        }
        self.wrote = true;
        for op in ops.into_iter().rev() {
            self.inner.remove_operation(op).await?;
        }
        self.inner.delete_task(META_UUID).await?;
        Ok(())
    }

    async fn pass_on_held(&mut self) -> TcResult<()> {
        for op in std::mem::take(&mut self.held) {
            self.inner.add_operation(op).await?;
        }
        Ok(())
    }
}

#[async_trait]
impl StorageTxn for TapTxn<'_> {
    async fn get_task(&mut self, uuid: Uuid) -> TcResult<Option<TaskMap>> {
        self.inner.get_task(uuid).await
    }
    /// Reads the tasks of the working set, which isn't kept.
    async fn get_pending_tasks(&mut self) -> TcResult<Vec<(Uuid, TaskMap)>> {
        Err(taskchampion::Error::Database(
            "Velvet keeps no working set".into(),
        ))
    }
    async fn create_task(&mut self, uuid: Uuid) -> TcResult<bool> {
        self.wrote = true;
        self.inner.create_task(uuid).await
    }
    async fn set_task(&mut self, uuid: Uuid, task: TaskMap) -> TcResult<()> {
        self.wrote = true;
        self.inner.set_task(uuid, task).await
    }
    async fn delete_task(&mut self, uuid: Uuid) -> TcResult<bool> {
        self.wrote = true;
        self.inner.delete_task(uuid).await
    }
    async fn all_tasks(&mut self) -> TcResult<Vec<(Uuid, TaskMap)>> {
        if self.rebuilds_working_set {
            // It only looks for tasks to add to the working set.
            return Ok(Vec::new());
        }
        #[cfg(test)]
        self.seen.full_reads.fetch_add(1, Ordering::Relaxed);
        self.inner.all_tasks().await
    }
    async fn all_task_uuids(&mut self) -> TcResult<Vec<Uuid>> {
        self.inner.all_task_uuids().await
    }
    async fn base_version(&mut self) -> TcResult<VersionId> {
        self.inner.base_version().await
    }
    async fn set_base_version(&mut self, version: VersionId) -> TcResult<()> {
        self.wrote = true;
        self.inner.set_base_version(version).await
    }
    async fn get_task_operations(&mut self, uuid: Uuid) -> TcResult<Vec<Operation>> {
        self.pass_on_held().await?;
        self.inner.get_task_operations(uuid).await
    }
    // TaskChampion 3.2 counts local operations by reading them all, so the
    // copy is taken here; `num_unsynced_operations` below covers a version
    // that counts them directly.
    async fn unsynced_operations(&mut self) -> TcResult<Vec<Operation>> {
        self.pass_on_held().await?;
        let ops = self.inner.unsynced_operations().await?;
        self.keep(&ops);
        self.all_synced = ops.is_empty();
        Ok(ops)
    }
    async fn num_unsynced_operations(&mut self) -> TcResult<usize> {
        self.pass_on_held().await?;
        if self.armed() {
            let ops = self.inner.unsynced_operations().await?;
            self.keep(&ops);
        }
        self.inner.num_unsynced_operations().await
    }
    async fn add_operation(&mut self, op: Operation) -> TcResult<()> {
        self.wrote = true;
        self.held.push(op);
        Ok(())
    }
    async fn remove_operation(&mut self, op: Operation) -> TcResult<()> {
        self.wrote = true;
        self.pass_on_held().await?;
        self.inner.remove_operation(op).await
    }
    /// TaskChampion keeps every operation and marks it as synced here, which
    /// on IndexedDB writes each one twice and walks the whole history at every
    /// sync. Nothing needs them: undo after a sync has its own record
    /// ([`super::undo`]), and a replica that starts from a snapshot has none
    /// either. So the pulled ones are dropped and the sent ones taken out.
    /// Operations that earlier versions kept stay, unread.
    async fn sync_complete(&mut self) -> TcResult<()> {
        let idle = self.all_synced && !self.wrote;
        self.seen.idle_sync.store(idle, Ordering::Relaxed);
        self.held.clear();
        if self.all_synced {
            return Ok(());
        }
        #[cfg(test)]
        self.seen.sync_completes.fetch_add(1, Ordering::Relaxed);
        let sent = self.inner.unsynced_operations().await?;
        // Taking one out reads them all, so a big upload is marked instead.
        if sent.len() > REMOVE_AT_MOST {
            return self.inner.sync_complete().await;
        }
        for op in sent.into_iter().rev() {
            if self.inner.remove_operation(op).await.is_err() {
                return self.inner.sync_complete().await;
            }
        }
        Ok(())
    }
    /// The working set is Taskwarrior's short numbers for the pending tasks.
    /// Velvet never reads it, and TaskChampion rebuilds it after every sync: on
    /// IndexedDB each task added walks the whole set (3.2), which took minutes
    /// on a new device with 5,000 tasks. So it always reads as empty, and
    /// nothing is written to it.
    async fn get_working_set(&mut self) -> TcResult<Vec<Option<Uuid>>> {
        self.rebuilds_working_set = true;
        Ok(vec![None])
    }
    async fn add_to_working_set(&mut self, _: Uuid) -> TcResult<usize> {
        Ok(1)
    }
    async fn set_working_set_item(&mut self, _: usize, _: Option<Uuid>) -> TcResult<()> {
        Ok(())
    }
    async fn clear_working_set(&mut self) -> TcResult<()> {
        Ok(())
    }
    async fn is_empty(&mut self) -> TcResult<bool> {
        if self.seen.drops_settings.swap(false, Ordering::Relaxed) {
            self.pass_on_held().await?;
            self.drop_settings().await?;
        }
        // It reads every task to find out; a replica that synced isn't empty.
        if !self.inner.base_version().await?.is_nil() {
            return Ok(false);
        }
        self.pass_on_held().await?;
        self.inner.is_empty().await
    }
    async fn commit(&mut self) -> TcResult<()> {
        self.pass_on_held().await?;
        self.inner.commit().await
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use crate::model::{ListKey, NewTask, TaskPatch};
    use crate::store::Store;
    use crate::test_support::{Account, spawn_velvet_server};
    use taskchampion::storage::Storage;
    use taskchampion::storage::inmemory::InMemoryStorage;
    use taskchampion::{Operation, SqliteStorage};

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    fn task(title: &str) -> NewTask {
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

    fn retitle(title: &str) -> TaskPatch {
        TaskPatch {
            title: Some(title.into()),
            ..Default::default()
        }
    }

    async fn reads_through<S: Storage>(storage: S, acct: &Account) {
        let mut s = Store::open(storage, TZ).await.unwrap();
        let id = s.add_task(task("one")).await.unwrap();
        s.update_task(id, retitle("two")).await.unwrap();
        s.sync(&acct.config(false)).await.unwrap();
        assert!(s.unsynced_operations().await.unwrap().is_empty());

        s.update_task(id, retitle("three")).await.unwrap();
        let ops = s.unsynced_operations().await.unwrap();
        // Exactly the last command: its undo point and its updates.
        assert_eq!(ops, s.replica.get_undo_operations().await.unwrap());
        assert_eq!(ops.first(), Some(&Operation::UndoPoint));
        assert!(ops.iter().any(|o| matches!(o,
            Operation::Update { uuid, property, old_value, value, .. }
                if *uuid == id.0 && property == "description"
                    && old_value.as_deref() == Some("two")
                    && value.as_deref() == Some("three"))));
        assert!(
            !ops.iter()
                .any(|o| matches!(o, Operation::Create { .. } | Operation::Delete { .. })),
            "{ops:?}"
        );
        // The tap is transparent: counting still works and the flag is off.
        assert_eq!(
            s.num_local_operations().await.unwrap(),
            ops.iter().filter(|o| !o.is_undo_point()).count()
        );
        assert!(matches!(*s.want.lock().unwrap(), super::Want::Off));
    }

    #[tokio::test]
    async fn unsynced_operations_reads_through_the_tap() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        reads_through(InMemoryStorage::new(), &Account::new(&srv).await).await;
        let tmp = tempfile::tempdir().unwrap();
        let sqlite = SqliteStorage::new(
            tmp.path(),
            taskchampion::storage::AccessMode::ReadWrite,
            true,
        )
        .await
        .unwrap();
        reads_through(sqlite, &Account::new(&srv).await).await;
    }

    /// Only the end of a sync makes an operation history: anything else that
    /// is committed is stored, to be sent later.
    #[tokio::test]
    async fn held_operations_survive_a_commit_without_a_sync() {
        let uuid = uuid::Uuid::new_v4();
        let op = |p: &str| Operation::Update {
            uuid,
            property: p.into(),
            old_value: None,
            value: Some("v".into()),
            timestamp: chrono::Utc::now(),
        };
        let (one, two, three) = (op("one"), op("two"), op("three"));
        let (mut tap, _, _) = super::Tap::new(InMemoryStorage::new());
        let mut txn = tap.txn().await.unwrap();
        txn.create_task(uuid).await.unwrap();
        txn.add_operation(one.clone()).await.unwrap();
        txn.add_operation(two.clone()).await.unwrap();
        assert_eq!(txn.num_unsynced_operations().await.unwrap(), 2);
        txn.remove_operation(two).await.unwrap();
        txn.add_operation(three.clone()).await.unwrap();
        txn.commit().await.unwrap();
        drop(txn);
        let mut txn = tap.txn().await.unwrap();
        let want = vec![one, three];
        assert_eq!(txn.unsynced_operations().await.unwrap(), want);
        assert_eq!(txn.get_task_operations(uuid).await.unwrap(), want);
    }

    #[tokio::test]
    async fn no_working_set_is_written() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let acct = Account::new(&srv).await;
        let mut a = Store::open(InMemoryStorage::new(), TZ).await.unwrap();
        a.add_task(task("one")).await.unwrap();
        a.sync(&acct.config(false)).await.unwrap();

        let tmp = tempfile::tempdir().unwrap();
        let sqlite = || {
            SqliteStorage::new(
                tmp.path(),
                taskchampion::storage::AccessMode::ReadWrite,
                true,
            )
        };
        let mut b = Store::open(sqlite().await.unwrap(), TZ).await.unwrap();
        b.sync(&acct.config(false)).await.unwrap();
        b.add_task(task("two")).await.unwrap();
        b.sync(&acct.config(false)).await.unwrap();
        assert_eq!(b.index().tasks.len(), 2);
        drop(b);
        let mut raw = sqlite().await.unwrap();
        let mut txn = raw.txn().await.unwrap();
        assert_eq!(txn.get_working_set().await.unwrap(), vec![None]);
        assert_eq!(
            txn.all_tasks()
                .await
                .unwrap()
                .iter()
                .filter(|(_, t)| t.get("status").is_some_and(|s| s == "pending"))
                .count(),
            2
        );
    }
}
