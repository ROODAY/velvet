//! Building blocks for joining a sync key: a read-only probe of what the
//! server holds. The join flow itself is built on these.

use crate::error::Result;
use crate::index::Index;
use crate::keys::{META_UUID, ORDER, STATUS};
use crate::model::{ListRecord, MetaRecord, TaskStatus};
use crate::order::key_between;
use crate::record::{Record, parse_record};
use crate::restore::{Device, Renewed, TaskMap, renewed};
use crate::store::{Store, has_data};
use crate::sync::{SyncConfig, map_sync_error};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use taskchampion::server::Server;
use taskchampion::storage::Storage;
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Operation, Replica, TaskData};
use uuid::Uuid;

/// What to do with this device's own data when joining a key whose server
/// also has data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum JoinMode {
    /// Keep both; the account's list order and My Tasks settings win.
    Merge,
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
/// is in it, so the two aren't the same account's. Callers offer merge or
/// keep-server instead.
pub const OTHER_TASKS: &str =
    "this account holds other tasks than the ones this device synced, so rejoining would mix them";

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
}

/// What of `device` goes along when it is merged into an account that holds
/// `account`: not its settings, if the account has some, nor what was deleted
/// here, nor lists that the account has by name. The other lists come after the
/// account's.
///
/// Of a task that the account has too, the later change counts, as in any sync.
/// A deletion only does if the account has it from this device (`arrived`, in an
/// earlier try).
pub(crate) fn to_merge(
    mut device: Device,
    account: &HashMap<Uuid, TaskMap>,
    arrived: &HashSet<Uuid>,
) -> Device {
    let tz = chrono_tz::UTC;
    let remote = summarize(account.iter().map(|(uuid, map)| (*uuid, map.clone())));
    if remote.meta.is_some() {
        device.records.remove(&META_UUID);
    }
    let own = |uuid: &Uuid| !account.contains_key(uuid);
    device.records.retain(|uuid, map| {
        let deleted = map.get(STATUS).is_some_and(|s| s == "deleted");
        !deleted || (!own(uuid) && arrived.contains(uuid))
    });

    let mut taken: HashSet<String> = remote.list_entries.iter().map(|(n, _)| n.clone()).collect();
    let orders = remote.list_entries.iter().filter_map(|(_, o)| o.clone());
    let mut last_order: Option<String> = orders.max();
    if let Some(meta) = &remote.meta {
        // A list named like My Tasks is My Tasks (as in `views`).
        taken.extend(meta.my_tasks_name.as_deref().and_then(norm));
        last_order = last_order.max(meta.my_tasks_order.clone());
    }
    let own_lists = device.records.iter().filter(|(uuid, _)| own(uuid));
    let mut lists: Vec<ListRecord> = own_lists
        .filter_map(|(uuid, map)| match parse_record(*uuid, map, tz) {
            Record::List(list) => Some(list),
            _ => None,
        })
        .collect();
    // Their current relative order, as the list views rank it.
    lists.sort_by_cached_key(|l| {
        (
            l.order.is_none(),
            l.order.clone(),
            l.name.to_lowercase(),
            l.uuid,
        )
    });
    for list in lists {
        if norm(&list.name).is_none_or(|n| taken.contains(&n)) {
            device.records.remove(&list.uuid);
        } else if let Some(map) = device.records.get_mut(&list.uuid) {
            let order = key_between(last_order.as_deref(), None);
            map.insert(ORDER.into(), order.clone());
            last_order = Some(order);
        }
    }

    // Both sides are kept, so what the account doesn't have is new to it, also
    // if it was removed there once; and nothing is removed from the account.
    device
        .unsynced
        .retain(|op| !matches!(op, Operation::Delete { .. }));
    let new = device.records.keys().filter(|uuid| own(uuid));
    let new = new.map(|uuid| Operation::Create { uuid: *uuid });
    device.unsynced.extend(new);
    device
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
    async fn write_meta_leaves_no_undo_point() {
        let mut t = mem_store(TZ).await;
        let before = t.num_local_operations().await.unwrap();
        t.write_meta(&crate::MetaRecord::default()).await.unwrap();
        assert!(
            t.num_local_operations().await.unwrap() > before,
            "unchanged meta values are still rewritten"
        );
        assert!(!t.undo().await.unwrap());
    }
}
