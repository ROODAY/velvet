//! The write side: commands become TaskChampion operations, and the in-memory
//! index is refreshed after every commit.

mod lists;
pub(crate) mod tap;
mod tasks;

use crate::error::{Result, VelvetError};
use crate::index::Index;
use crate::keys::{META_UUID, MODIFIED, decode_ts, encode_ts};
use crate::model::MetaRecord;
use crate::record::{Record, force_meta_fields, parse_record, write_meta_fields};
use crate::sync::{SyncConfig, SyncOutcome, map_sync_error};
use chrono_tz::Tz;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tap::Tap;
use taskchampion::server::Server;
use taskchampion::storage::Storage;
use taskchampion::{Operation, Operations, Replica, TaskData};
use uuid::Uuid;

/// Above this many records, [`Store::stamp_modified`] reads them all at once.
const STAMP_ONE_BY_ONE: usize = 8;

pub struct Store<S: Storage> {
    replica: Replica<Tap<S>>,
    /// Shared with the replica's storage (see [`tap`]).
    want: tap::Shared,
    index: Arc<Index>,
    tz: Tz,
}

impl<S: Storage> Store<S> {
    /// Opens the store: expires old deleted tasks, makes sure the meta record
    /// exists, and builds the index.
    pub async fn open(storage: S, tz: Tz) -> Result<Store<S>> {
        Self::open_with(storage, tz, true).await
    }

    /// Like [`Store::open`] but without creating the meta record, so a fresh
    /// store holds no operations at all and a sync of it uploads nothing.
    pub(crate) async fn open_bare(storage: S, tz: Tz) -> Result<Store<S>> {
        Self::open_with(storage, tz, false).await
    }

    async fn open_with(storage: S, tz: Tz, with_meta: bool) -> Result<Store<S>> {
        let (storage, want) = Tap::new(storage);
        let mut replica = Replica::new(storage);
        replica.expire_tasks().await?;
        let mut store = Store {
            replica,
            want,
            index: Arc::new(Index::from_records([], tz)),
            tz,
        };
        if with_meta {
            store.ensure_meta().await?;
        }
        store.refresh().await?;
        Ok(store)
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    /// The current index as a shared snapshot: publishing it is an `Arc` clone.
    pub fn index_arc(&self) -> Arc<Index> {
        self.index.clone()
    }

    /// Switches the time zone and rebuilds the index (dates and "today"
    /// depend on it). Does nothing when the zone is unchanged.
    pub async fn set_tz(&mut self, tz: Tz) -> Result<()> {
        if tz == self.tz {
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.tz, tz);
        let rebuilt = self.refresh().await;
        if rebuilt.is_err() {
            // Keep the zone and the index in agreement.
            self.tz = previous;
        }
        rebuilt
    }

    /// Today's date in the store's time zone.
    pub(crate) fn today(&self) -> chrono::NaiveDate {
        chrono::Utc::now().with_timezone(&self.tz).date_naive()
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

    /// Syncs with the server. A failed sync leaves local data intact; the index
    /// always reflects whatever was applied.
    pub async fn sync(&mut self, cfg: &SyncConfig) -> Result<SyncOutcome> {
        let mut server = crate::sync::connect(cfg).await?;
        self.sync_with(&mut server, cfg.avoid_snapshots).await
    }

    /// [`Store::sync`], plus the first version this sync uploaded with the
    /// nil parent, if the server accepted one (even when the sync then
    /// failed).
    pub(crate) async fn sync_recording(
        &mut self,
        cfg: &SyncConfig,
    ) -> (Result<SyncOutcome>, Option<Uuid>) {
        let (mut server, first) = match crate::sync::connect_recording(cfg).await {
            Ok(c) => c,
            Err(e) => return (Err(e), None),
        };
        let out = self.sync_with(&mut server, cfg.avoid_snapshots).await;
        let first = *first.lock().unwrap_or_else(|e| e.into_inner());
        (out, first)
    }

    pub(crate) async fn sync_with(
        &mut self,
        server: &mut Box<dyn Server>,
        avoid_snapshots: bool,
    ) -> Result<SyncOutcome> {
        let before = self.index.clone();
        let pending = self
            .replica
            .num_local_operations()
            .await
            .map_err(map_sync_error)?;
        let synced = self.replica.sync(server, avoid_snapshots).await;
        // A failed sync may still have applied pulled versions, so always refresh.
        self.refresh().await?;
        synced.map_err(map_sync_error)?;
        Ok(SyncOutcome {
            changed: self.index != before,
            sent: pending > 0,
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
        let mut ops = ops;
        self.stamp_modified(&mut ops).await?;
        self.replica.commit_operations(ops).await?;
        self.refresh().await
    }

    /// Sets `modified` to now on every record `ops` create or change, unless
    /// `ops` set it themselves (a re-import keeps each record's own). The
    /// rejoin conflict check (`crate::rejoin`) compares edits against it.
    async fn stamp_modified(&mut self, ops: &mut Operations) -> Result<()> {
        let mut touched = Vec::new();
        let mut skip = HashSet::new();
        for op in ops.iter() {
            match op {
                Operation::Update { uuid, property, .. } if property == MODIFIED => {
                    skip.insert(*uuid);
                }
                Operation::Create { uuid } | Operation::Update { uuid, .. } => {
                    touched.push(*uuid);
                }
                // A removed record takes no more updates.
                Operation::Delete { uuid, .. } => {
                    skip.insert(*uuid);
                }
                Operation::UndoPoint => {}
            }
        }
        touched.retain(|uuid| skip.insert(*uuid));
        // One read per record is a transaction each; a big batch reads all.
        let mut current: HashMap<Uuid, Option<String>> = HashMap::new();
        if touched.len() > STAMP_ONE_BY_ONE {
            for (uuid, data) in self.all_data().await? {
                current.insert(uuid, data.get(MODIFIED).map(String::from));
            }
        } else {
            for uuid in &touched {
                let data = self.load_data(*uuid).await?;
                current.insert(*uuid, data.and_then(|d| d.get(MODIFIED).map(String::from)));
            }
        }
        let now = chrono::Utc::now();
        let stamp = encode_ts(now);
        for uuid in touched {
            let old_value = current.remove(&uuid).flatten();
            // Never back: a stamp from a clock ahead of this one stays.
            if old_value
                .as_deref()
                .and_then(decode_ts)
                .is_some_and(|t| t.timestamp() >= now.timestamp())
            {
                continue;
            }
            ops.push(Operation::Update {
                uuid,
                property: MODIFIED.to_string(),
                old_value,
                value: Some(stamp.clone()),
                timestamp: now,
            });
        }
        Ok(())
    }

    /// Loads the stored data for `uuid`, if the record exists.
    pub(crate) async fn load_data(&mut self, uuid: Uuid) -> Result<Option<TaskData>> {
        Ok(self.replica.get_task_data(uuid).await?)
    }

    /// Every stored record, including deleted tasks and the meta record.
    pub(crate) async fn all_data(&mut self) -> Result<HashMap<Uuid, TaskData>> {
        Ok(self.replica.all_task_data().await?)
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
        self.index = Arc::new(Index::from_records(records, tz));
        Ok(())
    }

    /// Creates the meta record (schema 3) if absent; rejects schema 1 data.
    /// Deliberately has no undo
    /// point, so it is never undoable.
    async fn ensure_meta(&mut self) -> Result<()> {
        if let Some(data) = self.load_data(META_UUID).await?
            && let Record::Meta(meta) = parse_record(
                META_UUID,
                &data.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                self.tz,
            )
        {
            // Schema 1 stored the date in `due`; there is no migration.
            if meta.schema == 1 {
                return Err(VelvetError::Corrupt("schema 1 data: re-import".into()));
            }
            return Ok(());
        }
        let mut ops = Operations::new();
        // A synced record may already sit at `META_UUID` without being a meta
        // record: write onto it rather than creating it a second time.
        let mut data = match self.load_data(META_UUID).await? {
            Some(existing) => existing,
            None => TaskData::create(META_UUID, &mut ops),
        };
        write_meta_fields(&mut data, &MetaRecord::default(), None, &mut ops);
        self.replica.commit_operations(ops).await?;
        Ok(())
    }
}

/// Whether `records` hold at least one task or list that is not deleted.
/// Completed tasks count; the meta record never does. The time zone passed to
/// `parse_record` is irrelevant here: it affects only date fields, never
/// whether a record is a live task or list.
pub(crate) fn has_data(records: &HashMap<Uuid, TaskData>) -> bool {
    records.iter().any(|(uuid, data)| {
        let map: HashMap<String, String> =
            data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        match parse_record(*uuid, &map, chrono_tz::UTC) {
            Record::Task(t) => t.status != crate::model::TaskStatus::Deleted,
            Record::List(l) => !l.deleted,
            Record::Meta(_) | Record::Ignored => false,
        }
    })
}

/// Building blocks for joining a sync key (see `join`).
impl<S: Storage> Store<S> {
    /// Local records whose uuid is not in `remote`, excluding the meta record.
    pub(crate) async fn own_records(
        &mut self,
        remote: &HashSet<Uuid>,
    ) -> Result<HashMap<Uuid, TaskData>> {
        let mut all = self.all_data().await?;
        all.retain(|uuid, _| *uuid != META_UUID && !remote.contains(uuid));
        Ok(all)
    }

    /// Every record, meta and deleted ones included, as plain property maps.
    pub(crate) async fn export_all(&mut self) -> Result<Vec<(Uuid, HashMap<String, String>)>> {
        Ok(self
            .all_data()
            .await?
            .into_iter()
            .map(|(uuid, data)| {
                (
                    uuid,
                    data.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                )
            })
            .collect())
    }

    /// Commits each record as new, unsynced operations (a Create unless the
    /// record exists here already, then one Update per property), with no
    /// undo point.
    pub(crate) async fn import_as_new(
        &mut self,
        recs: Vec<(Uuid, HashMap<String, String>)>,
    ) -> Result<()> {
        let mut ops = Operations::new();
        for (uuid, props) in recs {
            let mut data = match self.load_data(uuid).await? {
                Some(existing) => existing,
                None => TaskData::create(uuid, &mut ops),
            };
            for (k, v) in props {
                data.update(k, Some(v), &mut ops);
            }
        }
        self.commit(ops).await
    }

    /// Writes every meta field as a fresh operation, with no undo point.
    pub(crate) async fn write_meta(&mut self, meta: &MetaRecord) -> Result<()> {
        let mut ops = Operations::new();
        let mut data = match self.load_data(META_UUID).await? {
            Some(existing) => existing,
            None => TaskData::create(META_UUID, &mut ops),
        };
        force_meta_fields(&mut data, meta, &mut ops);
        self.commit(ops).await
    }

    /// The time zone the store currently uses.
    pub(crate) fn tz(&self) -> Tz {
        self.tz
    }

    /// Whether the replica holds operations not yet synced.
    pub(crate) async fn has_unsynced_ops(&mut self) -> Result<bool> {
        Ok(self.replica.num_local_operations().await? > 0)
    }

    /// Every operation not yet synced, undo points included, in order.
    pub async fn unsynced_operations(&mut self) -> Result<Vec<Operation>> {
        *self.want.lock().unwrap_or_else(|e| e.into_inner()) = tap::Want::Armed;
        let counted = self.replica.num_local_operations().await;
        let got = std::mem::take(&mut *self.want.lock().unwrap_or_else(|e| e.into_inner()));
        counted?;
        match got {
            tap::Want::Got(ops) => Ok(ops),
            // TaskChampion counted without reading through the storage.
            _ => Err(VelvetError::Corrupt(
                "couldn't read the unsynced changes".into(),
            )),
        }
    }

    /// Replays the device's unsynced `edits` onto this (freshly pulled)
    /// replica with the conflict check ([`crate::rejoin::plan`]), commits
    /// them as new unsynced operations without an undo point, and returns
    /// how many records got an applied edit (see [`crate::rejoin::plan`]).
    pub async fn replay(&mut self, edits: &crate::rejoin::Edits) -> Result<usize> {
        use crate::rejoin::Change;
        let server: HashMap<Uuid, crate::rejoin::TaskMap> =
            self.export_all().await?.into_iter().collect();
        let (changes, applied) = crate::rejoin::plan(edits, &server);
        let mut ops = Operations::new();
        let mut open: HashMap<Uuid, TaskData> = HashMap::new();
        for change in changes {
            match change {
                Change::Create(uuid) => {
                    open.insert(uuid, TaskData::create(uuid, &mut ops));
                }
                Change::Update {
                    uuid,
                    property,
                    value,
                } => {
                    let data = match open.entry(uuid) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            match self.replica.get_task_data(uuid).await? {
                                Some(data) => e.insert(data),
                                None => continue,
                            }
                        }
                    };
                    data.update(property, value, &mut ops);
                }
                Change::Delete(uuid) => {
                    let data = match open.remove(&uuid) {
                        Some(data) => Some(data),
                        None => self.load_data(uuid).await?,
                    };
                    if let Some(mut data) = data {
                        data.delete(&mut ops);
                    }
                }
            }
        }
        self.commit(ops).await?;
        Ok(applied)
    }

    /// Unsynced local operations (for tests).
    #[cfg(test)]
    pub(crate) async fn num_local_operations(&mut self) -> Result<usize> {
        Ok(self.replica.num_local_operations().await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::mem_store;

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn meta_created_once() {
        use crate::keys::META_UUID;
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        // `TempDir` removes the directory even if an assertion panics.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let open = || SqliteStorage::new(dir, AccessMode::ReadWrite, true);

        let mut first = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let n1 = first.replica.num_local_operations().await.unwrap();
        assert!(n1 > 0);
        drop(first);

        let mut second = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let n2 = second.replica.num_local_operations().await.unwrap();
        assert_eq!(n1, n2, "reopening must not write the meta record again");
        assert_eq!(second.index().meta.schema, 3);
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
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn schema1_is_rejected_at_open() {
        use crate::error::VelvetError;
        use crate::keys::{META_UUID, SCHEMA};
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert_eq!(s.index().meta.schema, 3);
        // Rewrite the stored meta record as schema 1, then reopen through `Store::open`.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        data.update(SCHEMA, Some("1".to_string()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        drop(s);
        let err = Store::open(open().await.unwrap(), TZ).await.err().unwrap();
        assert!(
            matches!(&err, VelvetError::Corrupt(m) if m == "schema 1 data: re-import"),
            "{err:?}"
        );
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn open_expires_old_deleted_tasks() {
        use crate::keys::{MODIFIED, encode_ts};
        use crate::model::{ListKey, NewTask};
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let new = |title: &str| NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        };
        let (old, recent) = (
            s.add_task(new("old")).await.unwrap(),
            s.add_task(new("recent")).await.unwrap(),
        );
        s.delete_task(old).await.unwrap();
        s.delete_task(recent).await.unwrap();
        // Back-date `old` past TaskChampion's 180 days; `recent` keeps its stamp.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(old.0).await.unwrap().unwrap();
        let when = chrono::Utc::now() - chrono::Duration::days(181);
        data.update(MODIFIED, Some(encode_ts(when)), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        drop(s);

        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert!(s.load_data(old.0).await.unwrap().is_none(), "expired");
        assert!(s.load_data(recent.0).await.unwrap().is_some(), "kept");
    }

    #[tokio::test]
    async fn ensure_meta_with_non_meta_record_at_meta_uuid() {
        use crate::keys::{KIND, KIND_SETTINGS, META_UUID, STATUS};
        let mut s = mem_store(TZ).await;
        // Turn the meta record into a plain pending task titled "x".
        let mut ops = taskchampion::Operations::new();
        let mut data = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        data.update(KIND, None, &mut ops);
        data.update(STATUS, Some("pending".to_string()), &mut ops);
        data.update("description", Some("x".to_string()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        let before = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        assert_eq!(before.get(KIND), None);

        s.ensure_meta().await.unwrap();
        s.refresh().await.unwrap();
        let after = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        assert_eq!(after.get(KIND), Some(KIND_SETTINGS));
        assert_eq!(s.index().meta.schema, 3);
        let creates = s
            .replica
            .get_task_operations(META_UUID)
            .await
            .unwrap()
            .iter()
            .filter(|o| matches!(o, taskchampion::Operation::Create { .. }))
            .count();
        assert_eq!(creates, 1, "the existing record must not be created again");
    }

    fn modified_of(data: &taskchampion::TaskData) -> Option<i64> {
        data.get(crate::keys::MODIFIED)
            .and_then(crate::keys::decode_ts)
            .map(|t| t.timestamp())
    }

    #[tokio::test]
    async fn commands_stamp_modified() {
        use crate::model::{ListKey, NewTask, TaskPatch};
        let mut s = mem_store(TZ).await;
        let before = chrono::Utc::now().timestamp();
        let id = s
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: "a".into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
            })
            .await
            .unwrap();
        let created = modified_of(&s.load_data(id.0).await.unwrap().unwrap()).unwrap();
        assert!(created >= before, "{created} < {before}");
        // Back-date it, then edit: the stamp moves to now, once per record.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(id.0).await.unwrap().unwrap();
        data.update(crate::keys::MODIFIED, Some("1000".into()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        s.update_task(
            id,
            TaskPatch {
                title: Some("b".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let ops = s.replica.get_undo_operations().await.unwrap();
        let stamps: Vec<_> = ops
            .iter()
            .filter(|o| matches!(o, Operation::Update { property, .. } if property == crate::keys::MODIFIED))
            .collect();
        assert_eq!(stamps.len(), 1, "{ops:?}");
        assert!(
            matches!(stamps[0], Operation::Update { old_value, .. } if old_value.as_deref() == Some("1000"))
        );
        assert!(modified_of(&s.load_data(id.0).await.unwrap().unwrap()).unwrap() >= before);
        // Undo restores the old stamp with the old title.
        assert!(s.undo().await.unwrap());
        assert_eq!(
            modified_of(&s.load_data(id.0).await.unwrap().unwrap()),
            Some(1000)
        );
    }

    #[tokio::test]
    async fn stamping_many_records_and_a_stamp_ahead() {
        let mut s = mem_store(TZ).await;
        let before = chrono::Utc::now().timestamp();
        // More records than are read one by one.
        let ids: Vec<Uuid> = (0..20).map(|i| Uuid::from_u128(100 + i)).collect();
        let recs = ids
            .iter()
            .map(|u| {
                let props = std::collections::HashMap::from([
                    ("description".to_string(), "x".to_string()),
                    ("status".to_string(), "pending".to_string()),
                ]);
                (*u, props)
            })
            .collect();
        s.import_as_new(recs).await.unwrap();
        for u in &ids {
            let m = modified_of(&s.load_data(*u).await.unwrap().unwrap()).unwrap();
            assert!(m >= before, "{m}");
        }
        // A stamp from a clock ahead of this one is not moved back.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(ids[0]).await.unwrap().unwrap();
        data.update(crate::keys::MODIFIED, Some("4000000000".into()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        s.update_task(
            crate::model::TaskId(ids[0]),
            crate::model::TaskPatch {
                title: Some("y".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            modified_of(&s.load_data(ids[0]).await.unwrap().unwrap()),
            Some(4000000000)
        );
    }

    #[tokio::test]
    async fn a_given_modified_is_kept() {
        // A re-import (`upload_to_server`) carries each record's own stamp.
        let mut s = mem_store(TZ).await;
        let u = Uuid::from_u128(7);
        let props = std::collections::HashMap::from([
            ("description".to_string(), "x".to_string()),
            ("status".to_string(), "pending".to_string()),
            (crate::keys::MODIFIED.to_string(), "1234".to_string()),
        ]);
        s.import_as_new(vec![(u, props)]).await.unwrap();
        assert_eq!(
            modified_of(&s.load_data(u).await.unwrap().unwrap()),
            Some(1234)
        );
    }

    #[tokio::test]
    async fn noop_command_does_not_consume_undo_step() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Work").await.unwrap();
        s.rename_list(&k, "Work").await.unwrap();
        s.set_list_sort(&k, crate::SortMode::MyOrder).await.unwrap();
        assert!(s.undo().await.unwrap());
        assert_eq!(
            crate::views::lists(
                s.index(),
                crate::test_support::today(),
                crate::test_support::now()
            )
            .len(),
            1,
            "undo reverted the create"
        );
        assert!(!s.undo().await.unwrap());
    }

    use std::cell::RefCell;
    use taskchampion::Operation;
    use uuid::Uuid;
    type Result<T> = std::result::Result<T, taskchampion::Error>;
    use std::rc::Rc;
    use taskchampion::server::{
        AddVersionResult, GetVersionResult, HistorySegment, Server, Snapshot, SnapshotUrgency,
        VersionId,
    };

    /// In-memory server shared between replicas; can be told to reject pushes.
    #[derive(Default)]
    struct Shared {
        versions: Vec<(VersionId, VersionId, HistorySegment)>,
        fail_add: bool,
    }
    struct FakeServer(Rc<RefCell<Shared>>);

    #[async_trait::async_trait(?Send)]
    impl Server for FakeServer {
        async fn add_version(
            &mut self,
            parent: VersionId,
            seg: HistorySegment,
        ) -> Result<(AddVersionResult, SnapshotUrgency)> {
            let mut s = self.0.borrow_mut();
            if s.fail_add {
                return Err(taskchampion::Error::Server("push failed".into()));
            }
            let latest = s.versions.last().map(|v| v.0).unwrap_or(Uuid::nil());
            if latest != parent {
                return Ok((
                    AddVersionResult::ExpectedParentVersion(latest),
                    SnapshotUrgency::None,
                ));
            }
            let id = Uuid::new_v4();
            s.versions.push((id, parent, seg));
            Ok((AddVersionResult::Ok(id), SnapshotUrgency::None))
        }
        async fn get_child_version(&mut self, parent: VersionId) -> Result<GetVersionResult> {
            Ok(self
                .0
                .borrow()
                .versions
                .iter()
                .find(|v| v.1 == parent)
                .map(|v| GetVersionResult::Version {
                    version_id: v.0,
                    parent_version_id: v.1,
                    history_segment: v.2.clone(),
                })
                .unwrap_or(GetVersionResult::NoSuchVersion))
        }
        async fn add_snapshot(&mut self, _: VersionId, _: Snapshot) -> Result<()> {
            Ok(())
        }
        async fn get_snapshot(&mut self) -> Result<Option<(VersionId, Snapshot)>> {
            Ok(None)
        }
        async fn latest_version_id(&mut self) -> Result<VersionId> {
            Ok(self
                .0
                .borrow()
                .versions
                .last()
                .map(|v| v.0)
                .unwrap_or(Uuid::nil()))
        }
    }

    #[tokio::test]
    async fn failed_push_leaves_state_consistent_and_retry_converges() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut a = mem_store(TZ).await;
        let mut b = mem_store(TZ).await;
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        a.create_list("From A").await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        // B has a local change, so its sync pulls A's version and then pushes.
        b.create_list("From B").await.unwrap();
        let before = b.index().clone();
        shared.borrow_mut().fail_add = true;
        assert!(b.sync_with(&mut sb, false).await.is_err());
        // TaskChampion syncs in one transaction, so the failure rolls back;
        // the index must match storage either way.
        let all = b.replica.all_task_data().await.unwrap().len();
        // `all` also counts the meta record, which is in neither map.
        assert_eq!(b.index().tasks.len() + b.index().lists.len() + 1, all);
        assert_eq!(*b.index(), before);
        // Recovers once the server accepts pushes, and gets A's data.
        shared.borrow_mut().fail_add = false;
        let out = b.sync_with(&mut sb, false).await.unwrap();
        assert!(out.changed);
        let names: Vec<String> = crate::views::lists(
            b.index(),
            crate::test_support::today(),
            crate::test_support::now(),
        )
        .into_iter()
        .map(|l| l.name)
        .collect();
        assert!(names.contains(&"From A".to_string()), "{names:?}");
    }
}
