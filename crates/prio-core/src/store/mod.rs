//! The write side: commands become TaskChampion operations, and the in-memory
//! index is refreshed after every commit.

mod lists;
mod tasks;

use crate::error::Result;
use crate::index::Index;
use crate::keys::META_UUID;
use crate::model::MetaRecord;
use crate::record::{Record, parse_record, write_meta_fields};
use crate::sync::{SyncConfig, SyncOutcome, map_sync_error};
use chrono_tz::Tz;
use std::collections::HashMap;
use taskchampion::storage::Storage;
use taskchampion::{Operation, Operations, Replica, ServerConfig, TaskData};
use uuid::Uuid;

pub struct Store<S: Storage> {
    replica: Replica<S>,
    index: Index,
    tz: Tz,
}

impl<S: Storage> Store<S> {
    /// Opens the store: expires old deleted tasks, makes sure the meta record
    /// exists, and builds the index.
    pub async fn open(storage: S, tz: Tz) -> Result<Store<S>> {
        let mut replica = Replica::new(storage);
        replica.expire_tasks().await?;
        let mut store = Store {
            replica,
            index: Index::from_records([], tz),
            tz,
        };
        store.ensure_meta().await?;
        store.refresh().await?;
        Ok(store)
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    /// Reverts the most recent command (everything back to its undo point).
    /// Returns `false` when there is nothing to undo.
    pub async fn undo(&mut self) -> Result<bool> {
        let ops = self.replica.get_undo_operations().await?;
        // Without an undo point the operations are merely "everything since the
        // last sync", which includes setup such as creating the meta record.
        if !ops.iter().any(|o| matches!(o, Operation::UndoPoint)) {
            return Ok(false);
        }
        if !self.replica.commit_reversed_operations(ops).await? {
            return Ok(false);
        }
        self.refresh().await?;
        Ok(true)
    }

    /// Syncs with the server. On any error the local data is left untouched.
    pub async fn sync(&mut self, cfg: &SyncConfig) -> Result<SyncOutcome> {
        let mut server = ServerConfig::Remote {
            url: cfg.url.clone(),
            client_id: cfg.client_id,
            encryption_secret: cfg.secret.clone(),
        }
        .into_server()
        .await
        .map_err(map_sync_error)?;
        let before = self.index.clone();
        self.replica
            .sync(&mut server, cfg.avoid_snapshots)
            .await
            .map_err(map_sync_error)?;
        self.refresh().await?;
        Ok(SyncOutcome {
            changed: self.index != before,
        })
    }

    // ---- helpers shared by command modules ----

    /// Starts the operations for one command. Every mutating command begins
    /// with this so a single `undo` reverts the whole command.
    pub(crate) fn begin(&self) -> Operations {
        vec![Operation::UndoPoint]
    }

    /// Commits `ops` in one go, then refreshes the index.
    /// Does nothing when `ops` holds only undo points (a no-op command), so it
    /// does not use up a user undo step.
    pub(crate) async fn commit(&mut self, ops: Operations) -> Result<()> {
        if ops.iter().all(|o| matches!(o, Operation::UndoPoint)) {
            return Ok(());
        }
        self.replica.commit_operations(ops).await?;
        self.refresh().await
    }

    /// Loads the stored data for `uuid`, if the record exists.
    pub(crate) async fn load_data(&mut self, uuid: Uuid) -> Result<Option<TaskData>> {
        Ok(self.replica.get_task_data(uuid).await?)
    }

    /// Rebuilds the index from storage.
    async fn refresh(&mut self) -> Result<()> {
        let all = self.replica.all_task_data().await?;
        let tz = self.tz;
        let records = all.into_iter().map(|(uuid, data)| {
            let map: HashMap<String, String> =
                data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            (uuid, parse_record(uuid, &map, tz))
        });
        self.index = Index::from_records(records, tz);
        Ok(())
    }

    /// Creates the meta record (schema 1) if absent. Deliberately has no undo
    /// point, so it is never undoable.
    async fn ensure_meta(&mut self) -> Result<()> {
        if let Some(data) = self.load_data(META_UUID).await?
            && matches!(
                parse_record(
                    META_UUID,
                    &data.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                    self.tz
                ),
                Record::Meta(_)
            )
        {
            return Ok(());
        }
        let mut ops = Operations::new();
        let mut data = TaskData::create(META_UUID, &mut ops);
        write_meta_fields(&mut data, &MetaRecord::default(), None, &mut ops);
        self.replica.commit_operations(ops).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::keys::META_UUID;
    use crate::test_support::mem_store;

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    #[tokio::test]
    async fn meta_created_once() {
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let dir = std::env::temp_dir().join(format!("prio-meta-once-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = || SqliteStorage::new(&dir, AccessMode::ReadWrite, true);

        let mut first = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let n1 = first.replica.num_local_operations().await.unwrap();
        assert!(n1 > 0);
        drop(first);

        let mut second = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let n2 = second.replica.num_local_operations().await.unwrap();
        assert_eq!(n1, n2, "reopening must not write the meta record again");
        assert_eq!(second.index().meta.schema, 1);
        // Setup is not undoable.
        assert!(!second.undo().await.unwrap());
        assert!(
            second
                .replica
                .get_task_data(META_UUID)
                .await
                .unwrap()
                .is_some()
        );
        drop(second);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn noop_command_does_not_consume_undo_step() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Work").await.unwrap();
        s.rename_list(&k, "Work").await.unwrap();
        s.set_list_sort(&k, crate::SortMode::MyOrder).await.unwrap();
        assert!(s.undo().await.unwrap());
        assert_eq!(
            crate::views::lists(s.index()).len(),
            1,
            "undo reverted the create"
        );
        assert!(!s.undo().await.unwrap());
    }
}
