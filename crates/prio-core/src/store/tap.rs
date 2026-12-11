//! A transparent wrapper around the replica's storage that can read the
//! unsynced operations out of it, through public TaskChampion APIs only.
//!
//! `Replica` owns its storage and has no method that returns the unsynced
//! operations. It does count them (`Replica::num_local_operations`), and the
//! count goes through a storage transaction. So the store arms [`Want`], asks
//! for the count, and the transaction copies the operations it reads out.
//! The same code works on SQLite, IndexedDB and memory.

use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use taskchampion::Operation;
use taskchampion::server::VersionId;
use taskchampion::storage::{Storage, StorageTxn, TaskMap};
use uuid::Uuid;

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

/// Wraps any storage; every call is delegated unchanged.
pub struct Tap<S: Storage> {
    inner: S,
    want: Shared,
}

impl<S: Storage> Tap<S> {
    pub(crate) fn new(inner: S) -> (Tap<S>, Shared) {
        let want = Shared::default();
        (
            Tap {
                inner,
                want: want.clone(),
            },
            want,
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
        }))
    }
}

struct TapTxn<'a> {
    inner: Box<dyn StorageTxn + Send + 'a>,
    want: Shared,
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
}

#[async_trait]
impl StorageTxn for TapTxn<'_> {
    async fn get_task(&mut self, uuid: Uuid) -> TcResult<Option<TaskMap>> {
        self.inner.get_task(uuid).await
    }
    async fn get_pending_tasks(&mut self) -> TcResult<Vec<(Uuid, TaskMap)>> {
        self.inner.get_pending_tasks().await
    }
    async fn create_task(&mut self, uuid: Uuid) -> TcResult<bool> {
        self.inner.create_task(uuid).await
    }
    async fn set_task(&mut self, uuid: Uuid, task: TaskMap) -> TcResult<()> {
        self.inner.set_task(uuid, task).await
    }
    async fn delete_task(&mut self, uuid: Uuid) -> TcResult<bool> {
        self.inner.delete_task(uuid).await
    }
    async fn all_tasks(&mut self) -> TcResult<Vec<(Uuid, TaskMap)>> {
        self.inner.all_tasks().await
    }
    async fn all_task_uuids(&mut self) -> TcResult<Vec<Uuid>> {
        self.inner.all_task_uuids().await
    }
    async fn base_version(&mut self) -> TcResult<VersionId> {
        self.inner.base_version().await
    }
    async fn set_base_version(&mut self, version: VersionId) -> TcResult<()> {
        self.inner.set_base_version(version).await
    }
    async fn get_task_operations(&mut self, uuid: Uuid) -> TcResult<Vec<Operation>> {
        self.inner.get_task_operations(uuid).await
    }
    // TaskChampion 3.2 counts local operations by reading them all, so the
    // copy is taken here; `num_unsynced_operations` below covers a version
    // that counts them directly.
    async fn unsynced_operations(&mut self) -> TcResult<Vec<Operation>> {
        let ops = self.inner.unsynced_operations().await?;
        self.keep(&ops);
        Ok(ops)
    }
    async fn num_unsynced_operations(&mut self) -> TcResult<usize> {
        if self.armed() {
            let ops = self.inner.unsynced_operations().await?;
            self.keep(&ops);
        }
        self.inner.num_unsynced_operations().await
    }
    async fn add_operation(&mut self, op: Operation) -> TcResult<()> {
        self.inner.add_operation(op).await
    }
    async fn remove_operation(&mut self, op: Operation) -> TcResult<()> {
        self.inner.remove_operation(op).await
    }
    async fn sync_complete(&mut self) -> TcResult<()> {
        self.inner.sync_complete().await
    }
    async fn get_working_set(&mut self) -> TcResult<Vec<Option<Uuid>>> {
        self.inner.get_working_set().await
    }
    async fn add_to_working_set(&mut self, uuid: Uuid) -> TcResult<usize> {
        self.inner.add_to_working_set(uuid).await
    }
    async fn set_working_set_item(&mut self, index: usize, uuid: Option<Uuid>) -> TcResult<()> {
        self.inner.set_working_set_item(index, uuid).await
    }
    async fn clear_working_set(&mut self) -> TcResult<()> {
        self.inner.clear_working_set().await
    }
    async fn is_empty(&mut self) -> TcResult<bool> {
        self.inner.is_empty().await
    }
    async fn commit(&mut self) -> TcResult<()> {
        self.inner.commit().await
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use crate::model::{ListKey, NewTask, TaskPatch};
    use crate::store::Store;
    use crate::test_support::{Account, spawn_prio_server};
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
        let Some(srv) = spawn_prio_server(false) else {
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
}
