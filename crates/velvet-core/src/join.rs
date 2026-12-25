//! Building blocks for joining a sync key: a read-only probe of what the
//! server holds. The join flow itself is built on these.

use crate::error::Result;
use crate::index::Index;
use crate::keys::{META_UUID, MODIFIED, decode_ts};
use crate::model::{ListRecord, MetaRecord, TaskStatus};
use crate::order::key_between;
use crate::record::{Record, force_meta_fields, parse_record, write_list_fields};
use crate::restore::{Renewed, renewed};
use crate::store::{Store, has_data};
use crate::sync::{SyncConfig, map_sync_error};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use taskchampion::server::Server;
use taskchampion::storage::Storage;
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Operations, Replica, TaskData};
use uuid::Uuid;

/// What to do with this device's own data when joining a key whose server
/// also has data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum JoinMode {
    /// Keep both; the account's list order and My Tasks settings win.
    Merge,
    /// Replace the account's data with this device's.
    KeepLocal,
    /// Discard this device's data and take the account's.
    KeepRemote,
    /// Same tasks, new history (after a key rotation, or a move to another
    /// server): combine the two ([`crate::restore`]). For the same account
    /// only: after
    /// `HistoryMismatch` callers offer this and `KeepRemote`; `Merge` stays
    /// the choice for another account.
    Rejoin,
}

/// The [`crate::VelvetError::HistoryMismatch`] message of a rejoin refused
/// because the account holds other tasks: none of the tasks this device synced
/// is in it, so the two aren't the same account's. Callers offer merge,
/// keep-local or keep-server instead.
pub const OTHER_TASKS: &str =
    "this account holds other tasks than the ones this device synced, so rejoining would mix them";

/// The [`crate::VelvetError::InvalidInput`] message of a rejoin refused
/// because the server has no data for the account. Callers point to the upload
/// instead.
pub const NO_TASKS: &str =
    "this server has no tasks for your account: upload this device's tasks instead";

/// Whether `e` is the [`NO_TASKS`] refusal.
pub fn is_no_tasks(e: &crate::VelvetError) -> bool {
    matches!(e, crate::VelvetError::InvalidInput(m) if m == NO_TASKS)
}

/// Whether `e` is the [`OTHER_TASKS`] refusal.
pub fn is_other_tasks(e: &crate::VelvetError) -> bool {
    matches!(e, crate::VelvetError::HistoryMismatch(m) if m == OTHER_TASKS)
}

/// Whether joining needs a question, and what the two sides hold.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct JoinCheck {
    /// Both sides have data and this is not the account the replica last used.
    pub ask: bool,
    /// The replica last synced with this very account.
    pub same_account: bool,
    /// Live tasks on the server.
    pub remote_tasks: usize,
    /// Live tasks on this device that are not on the server.
    pub local_tasks: usize,
}

/// What a sync key's server holds, as seen by [`probe_remote`].
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteSummary {
    /// Every record on the server except the meta record, deleted ones included.
    pub record_uuids: HashSet<Uuid>,
    /// At least one non-deleted task or list record.
    pub has_data: bool,
    /// Non-deleted task records.
    pub tasks: usize,
    /// Non-deleted list records.
    pub lists: usize,
    /// The server's meta record, if it has one.
    pub meta: Option<MetaRecord>,
    /// The replaced client ids in it.
    pub(crate) renewed: HashSet<Renewed>,
    /// `(normalised name, order)` of the server's lists, including names that
    /// exist only on tasks. Deleted records are excluded.
    pub list_entries: Vec<(String, Option<String>)>,
}

/// Syncs the key into a bare in-memory replica and summarises it. It never
/// opens a [`crate::store::Store`], so it creates no meta record, commits
/// nothing and uploads nothing, not even to an empty account.
pub async fn probe_remote(cfg: &SyncConfig) -> Result<RemoteSummary> {
    probe_remote_on(&mut crate::sync::connect(cfg).await?).await
}

/// [`probe_remote`] over a server that is already connected.
pub(crate) async fn probe_remote_on(server: &mut Box<dyn Server>) -> Result<RemoteSummary> {
    let mut replica = Replica::new(InMemoryStorage::new());
    replica.sync(server, true).await.map_err(map_sync_error)?;
    let all = replica.all_task_data().await?;
    Ok(summarize(all.iter().map(|(uuid, data)| {
        let map: HashMap<String, String> =
            data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        (*uuid, map)
    })))
}

fn summarize(records: impl Iterator<Item = (Uuid, HashMap<String, String>)>) -> RemoteSummary {
    let tz = chrono_tz::UTC;
    let mut record_uuids = HashSet::new();
    let mut meta = None;
    let mut ids = HashSet::new();
    let mut parsed = Vec::new();
    for (uuid, map) in records {
        if uuid != META_UUID {
            record_uuids.insert(uuid);
        }
        let rec = parse_record(uuid, &map, tz);
        if uuid == META_UUID
            && let Record::Meta(m) = &rec
        {
            meta = Some(m.clone());
            ids = renewed(map.keys());
        }
        parsed.push((uuid, rec));
    }
    let index = Index::from_records(parsed, tz);
    let tasks = index
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted)
        .count();
    let lists = index.lists.values().filter(|l| !l.deleted).count();
    RemoteSummary {
        record_uuids,
        has_data: tasks + lists > 0,
        tasks,
        lists,
        meta,
        renewed: ids,
        list_entries: crate::views::named_entries(&index),
    }
}

/// Lowercased, trimmed list name; `None` when empty (as `views::norm_name`).
fn norm(name: &str) -> Option<String> {
    let t = name.trim();
    (!t.is_empty()).then(|| t.to_lowercase())
}

fn plain_map(data: &TaskData) -> HashMap<String, String> {
    data.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The local, store-only steps of a join. Each commits at most one batch of
/// operations with no undo point, so a failure leaves nothing half-done and a
/// repeat after a failed sync is harmless.
impl<S: Storage> Store<S> {
    /// How many of this device's own (not on the server) records are live
    /// tasks, and whether they hold any data.
    pub(crate) async fn own_summary(&mut self, remote: &HashSet<Uuid>) -> Result<(bool, usize)> {
        let own = self.own_records(remote).await?;
        let tasks = own
            .iter()
            .filter(|(uuid, data)| {
                matches!(
                    parse_record(**uuid, &plain_map(data), chrono_tz::UTC),
                    Record::Task(t) if t.status != TaskStatus::Deleted
                )
            })
            .count();
        Ok((has_data(&own), tasks))
    }

    /// Merge: take the account's meta, drop this device's list records that
    /// the account already has by name, and put the lists only this device
    /// has after the account's last ordered list.
    pub(crate) async fn merge_fixup(&mut self, remote: &RemoteSummary) -> Result<()> {
        if let Some(meta) = &remote.meta {
            self.write_meta(meta).await?;
        }
        let tz = self.tz();
        let mut taken: HashSet<String> =
            remote.list_entries.iter().map(|(n, _)| n.clone()).collect();
        let mut last_order: Option<String> = remote
            .list_entries
            .iter()
            .filter_map(|(_, o)| o.clone())
            .max();
        if let Some(meta) = &remote.meta {
            // A list named like My Tasks is My Tasks (as in `views`).
            taken.extend(meta.my_tasks_name.as_deref().and_then(norm));
            last_order = last_order.max(meta.my_tasks_order.clone());
        }
        let own = self.own_records(&remote.record_uuids).await?;
        let mut ops = Operations::new();
        let mut kept: Vec<(ListRecord, TaskData)> = Vec::new();
        for (uuid, mut data) in own {
            let Record::List(list) = parse_record(uuid, &plain_map(&data), tz) else {
                continue;
            };
            if list.deleted {
                continue;
            }
            if norm(&list.name).is_none_or(|n| taken.contains(&n)) {
                // Hard delete: the account's record stays the only one.
                data.delete(&mut ops);
            } else {
                kept.push((list, data));
            }
        }
        // Their current relative order, as the list views rank it.
        kept.sort_by(|(a, _), (b, _)| {
            (a.order.is_none(), &a.order, a.name.to_lowercase(), a.uuid).cmp(&(
                b.order.is_none(),
                &b.order,
                b.name.to_lowercase(),
                b.uuid,
            ))
        });
        for (list, mut data) in kept {
            let order = key_between(last_order.as_deref(), None);
            let mut updated = list.clone();
            updated.order = Some(order.clone());
            write_list_fields(&mut data, &updated, Some(&list), &mut ops);
            last_order = Some(order);
        }
        self.commit(ops).await
    }

    /// Keep-local: makes this store hold exactly `recs` (this device's
    /// records, exported before the wipe) and writes `meta` with fresh
    /// timestamps. The store has just pulled the account's records, so every
    /// record that is not in `recs` is hard-deleted (a `Delete` of a record
    /// this replica holds wins over the server's Updates; of one it does not
    /// hold it would not, which is why keep-local pulls first). Records in
    /// both are made equal to `recs`. One commit, no undo point.
    pub(crate) async fn replace_all_with(
        &mut self,
        recs: Vec<(Uuid, HashMap<String, String>)>,
        meta: &MetaRecord,
    ) -> Result<()> {
        let mut want: HashMap<Uuid, HashMap<String, String>> = recs
            .into_iter()
            .filter(|(uuid, _)| *uuid != META_UUID)
            .collect();
        let mut ops = Operations::new();
        let mut uuids: Vec<Uuid> = self.all_data().await?.into_keys().collect();
        uuids.sort();
        for uuid in uuids {
            if uuid == META_UUID {
                continue;
            }
            let Some(mut data) = self.load_data(uuid).await? else {
                continue;
            };
            match want.remove(&uuid) {
                None => data.delete(&mut ops),
                Some(mut props) => {
                    // `modified` never moves back: the later of the two is
                    // kept (or the commit stamps now).
                    let exported = props.remove(MODIFIED);
                    let stale: Vec<String> = data
                        .iter()
                        .map(|(k, _)| k.clone())
                        .filter(|k| k != MODIFIED && !props.contains_key(k))
                        .collect();
                    for k in stale {
                        data.update(k, None, &mut ops);
                    }
                    for (k, v) in props {
                        if data.get(&k) != Some(v.as_str()) {
                            data.update(k, Some(v), &mut ops);
                        }
                    }
                    let secs = |v: Option<&str>| v.and_then(decode_ts).map(|t| t.timestamp());
                    if let Some(exported) = exported
                        && secs(Some(&exported)) > secs(data.get(MODIFIED))
                    {
                        data.update(MODIFIED, Some(exported), &mut ops);
                    }
                }
            }
        }
        for (uuid, props) in want {
            let mut data = TaskData::create(uuid, &mut ops);
            for (k, v) in props {
                data.update(k, Some(v), &mut ops);
            }
        }
        let mut data = match self.load_data(META_UUID).await? {
            Some(existing) => existing,
            None => TaskData::create(META_UUID, &mut ops),
        };
        force_meta_fields(&mut data, meta, &mut ops);
        self.commit(ops).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ListKey, NewTask};
    use crate::store::has_data;
    use crate::test_support::mem_store;

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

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

    #[tokio::test]
    async fn replace_all_never_moves_modified_back() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new_task("a")).await.unwrap();
        let b = s.add_task(new_task("b")).await.unwrap();
        let mut recs = s.export_all().await.unwrap();
        let ts = |s: &str| (MODIFIED.to_string(), s.to_string());
        // Here: `a` changed later than the export, `b` earlier.
        let set = |uuid: Uuid, v: &str| (uuid, HashMap::from([ts(v)]));
        s.import_as_new(vec![set(a.0, "4000000000"), set(b.0, "1000")])
            .await
            .unwrap();
        for (uuid, props) in &mut recs {
            if *uuid == a.0 || *uuid == b.0 {
                props.insert("description".into(), "kept".into());
                props.insert(MODIFIED.into(), "3000".into());
            }
        }
        s.replace_all_with(recs, &MetaRecord::default())
            .await
            .unwrap();
        let modified = |data: Option<TaskData>| data.unwrap().get(MODIFIED).map(String::from);
        assert_eq!(
            modified(s.load_data(a.0).await.unwrap()).as_deref(),
            Some("4000000000")
        );
        assert_eq!(
            modified(s.load_data(b.0).await.unwrap()).as_deref(),
            Some("3000")
        );
        assert_eq!(s.index().task(a).unwrap().title, "kept");
    }

    #[tokio::test]
    async fn has_data_rules() {
        let none = HashSet::new();
        let mut s = mem_store(TZ).await;
        // Fresh store: only the meta record.
        let own = s.own_records(&none).await.unwrap();
        assert!(own.is_empty());
        assert!(!has_data(&own));
        // The meta record on its own never counts, even if passed in.
        let all = s.all_data().await.unwrap();
        assert!(all.contains_key(&META_UUID));
        assert!(!has_data(&all));

        // Only a deleted task.
        let id = s.add_task(new_task("gone")).await.unwrap();
        s.delete_task(id).await.unwrap();
        let own = s.own_records(&none).await.unwrap();
        assert!(!own.is_empty(), "the soft-deleted record is still stored");
        assert!(!has_data(&own));

        // One open task.
        let mut s = mem_store(TZ).await;
        s.add_task(new_task("open")).await.unwrap();
        assert!(has_data(&s.own_records(&none).await.unwrap()));

        // One completed task.
        let mut s = mem_store(TZ).await;
        let id = s.add_task(new_task("done")).await.unwrap();
        s.complete(id).await.unwrap();
        assert!(has_data(&s.own_records(&none).await.unwrap()));

        // One list record.
        let mut s = mem_store(TZ).await;
        s.create_list("Work").await.unwrap();
        assert!(has_data(&s.own_records(&none).await.unwrap()));
    }

    #[tokio::test]
    async fn own_records_excludes_remote_and_meta() {
        let mut s = mem_store(TZ).await;
        let a = s.add_task(new_task("a")).await.unwrap();
        let b = s.add_task(new_task("b")).await.unwrap();
        let mut remote = HashSet::new();
        remote.insert(a.0);
        let own = s.own_records(&remote).await.unwrap();
        assert_eq!(own.keys().copied().collect::<Vec<_>>(), vec![b.0]);
        let all = s.own_records(&HashSet::new()).await.unwrap();
        assert_eq!(all.len(), 2);
        assert!(!all.contains_key(&META_UUID));
    }

    #[tokio::test]
    async fn import_as_new_and_write_meta_leave_no_undo_point() {
        let mut s = mem_store(TZ).await;
        let id = s.add_task(new_task("a")).await.unwrap();
        let exported = s.export_all().await.unwrap();
        assert!(exported.iter().any(|(u, _)| *u == META_UUID));
        let mut t = mem_store(TZ).await;
        t.import_as_new(exported).await.unwrap();
        assert!(t.index().tasks.contains_key(&id));
        assert!(!t.undo().await.unwrap(), "import is not undoable");
        let before = t.num_local_operations().await.unwrap();
        t.write_meta(&crate::MetaRecord::default()).await.unwrap();
        assert!(
            t.num_local_operations().await.unwrap() > before,
            "unchanged meta values are still rewritten"
        );
        assert!(!t.undo().await.unwrap());
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn merge_fixup_is_repeatable_after_a_failed_sync() {
        let Some(srv) = crate::test_support::spawn_velvet_server() else {
            return;
        };
        let k = crate::test_support::Account::new(&srv).await;
        let mut a = mem_store(TZ).await;
        a.create_list("Work").await.unwrap();
        a.create_list("Errands").await.unwrap();
        a.sync(&k.config(false)).await.unwrap();

        let mut b = mem_store(TZ).await;
        b.create_list("work").await.unwrap();
        b.create_list("Home").await.unwrap();
        let remote = probe_remote(&k.config(false)).await.unwrap();
        b.merge_fixup(&remote).await.unwrap();
        // The sync step fails.
        let mut dead = k.clone();
        dead.server = crate::sync::ServerUrl::parse("http://127.0.0.1:9").unwrap();
        assert!(b.sync(&dead.config(false)).await.is_err());
        let after_first = b.index().clone();
        // Retrying the fix-up changes no data (the meta is rewritten with the same values); then the sync succeeds.
        let remote = probe_remote(&k.config(false)).await.unwrap();
        b.merge_fixup(&remote).await.unwrap();
        assert_eq!(*b.index(), after_first);
        b.sync(&k.config(false)).await.unwrap();
        a.sync(&k.config(false)).await.unwrap();
        let names = |s: &crate::store::Store<_>| -> Vec<String> {
            crate::views::lists(
                s.index(),
                crate::test_support::today(),
                crate::test_support::now(),
            )
            .into_iter()
            .map(|l| l.name)
            .collect()
        };
        assert_eq!(names(&a), ["My Tasks", "Work", "Errands", "Home"]);
        assert_eq!(names(&b), names(&a));
    }
}
