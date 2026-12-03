//! The write side: commands become TaskChampion operations, and the in-memory
//! index is refreshed after every commit.

mod lists;

use crate::error::Result;
use crate::index::Index;
use crate::keys::META_UUID;
use crate::model::MetaRecord;
use crate::record::{Record, parse_record, write_meta_fields};
use chrono_tz::Tz;
use std::collections::HashMap;
use taskchampion::storage::Storage;
use taskchampion::{Operation, Operations, Replica, TaskData};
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

    // ---- helpers shared by command modules ----

    /// Starts the operations for one command. Every mutating command begins
    /// with this so a single `undo` reverts the whole command.
    pub(crate) fn begin(&self) -> Operations {
        vec![Operation::UndoPoint]
    }

    /// Commits `ops` in one go, then refreshes the index.
    pub(crate) async fn commit(&mut self, ops: Operations) -> Result<()> {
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
    use crate::record::{Record, parse_record};
    use crate::test_support::mem_store;
    use std::collections::HashMap;

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    #[tokio::test]
    async fn meta_created_once() {
        let mut store = mem_store(TZ).await;
        // Opening again over existing data must not add a second meta record.
        store.ensure_meta().await.unwrap();
        let all = store.replica.all_task_data().await.unwrap();
        let metas = all
            .iter()
            .filter(|(u, d)| {
                let m: HashMap<String, String> =
                    d.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                matches!(parse_record(**u, &m, TZ), Record::Meta(_))
            })
            .count();
        assert_eq!(metas, 1);
        assert!(all.contains_key(&META_UUID));
        assert_eq!(store.index().meta.schema, 1);
        // Setup is not undoable.
        assert!(!store.undo().await.unwrap());
        assert!(
            store
                .replica
                .get_task_data(META_UUID)
                .await
                .unwrap()
                .is_some()
        );
    }
}
