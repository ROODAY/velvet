//! Building blocks for joining a sync key: a read-only probe of what the
//! server holds. The join flow itself is built on these.

use crate::error::Result;
use crate::index::Index;
use crate::keys::META_UUID;
use crate::model::{MetaRecord, TaskStatus};
use crate::record::{Record, parse_record};
use crate::sync::{SyncConfig, map_sync_error};
use std::collections::{HashMap, HashSet};
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Replica, ServerConfig};
use uuid::Uuid;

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
    /// `(normalised name, order)` of the server's lists, including names that
    /// exist only on tasks. Deleted records are excluded.
    pub list_entries: Vec<(String, Option<String>)>,
}

/// Syncs the key into a bare in-memory replica and summarises it. It never
/// opens a [`crate::store::Store`], so it creates no meta record, commits
/// nothing and uploads nothing, not even to an empty account.
pub async fn probe_remote(cfg: &SyncConfig) -> Result<RemoteSummary> {
    let mut server = ServerConfig::Remote {
        url: cfg.url.clone(),
        client_id: cfg.client_id,
        encryption_secret: cfg.secret.clone(),
    }
    .into_server()
    .await
    .map_err(map_sync_error)?;
    let mut replica = Replica::new(InMemoryStorage::new());
    replica
        .sync(&mut server, true)
        .await
        .map_err(map_sync_error)?;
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
        list_entries: crate::views::named_entries(&index),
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
}
