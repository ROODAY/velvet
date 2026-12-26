//! Full JSON export of every stored record, and its restore.

use crate::error::{Result, VelvetError};
use crate::keys::{META_UUID, MODIFIED, SCHEMA_VERSION, decode_ts};
use crate::model::TaskStatus;
use crate::record::{Record, parse_record};
use crate::restore::GUESS;
use crate::store::Store;
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use taskchampion::Operation;
use taskchampion::storage::Storage;
use uuid::Uuid;

const FORMAT: &str = "velvet-backup";
const VERSION: u64 = 1;

/// What [`Store::restore_backup`] brought back.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct Restored {
    /// Open and completed tasks, subtasks included.
    pub tasks: usize,
    pub lists: usize,
    pub deleted_tasks: usize,
}

#[derive(Deserialize)]
struct Entry {
    uuid: Uuid,
    data: HashMap<String, String>,
}

fn invalid(message: impl Into<String>) -> VelvetError {
    VelvetError::InvalidInput(message.into())
}

/// The changes that make the records of the backup `json`, all of it checked.
fn read_backup(json: &str) -> Result<Vec<Operation>> {
    // Windows editors may put a byte order mark first.
    let doc: Value = serde_json::from_str(json.trim_start_matches('\u{feff}'))
        .map_err(|_| invalid("can't read the backup: not valid JSON, or cut off"))?;
    if doc["format"] != FORMAT {
        return Err(invalid("not a Velvet backup"));
    }
    let newer = || invalid("this backup is from a newer Velvet: update Velvet");
    match doc["version"].as_u64() {
        Some(VERSION) => {}
        Some(v) if v > VERSION => return Err(newer()),
        _ => return Err(invalid("not a Velvet backup")),
    }
    let records = doc["records"]
        .as_array()
        .ok_or_else(|| invalid("can't read the backup: it has no records"))?;
    let exported = doc["exported_at"]
        .as_str()
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.with_timezone(&Utc));

    let mut all = BTreeMap::new();
    for (n, record) in records.iter().enumerate() {
        let Entry { uuid, data } = Entry::deserialize(record)
            .map_err(|_| invalid(format!("can't read record {} of the backup", n + 1)))?;
        if uuid == META_UUID
            && let Record::Meta(meta) = parse_record(uuid, &data, chrono_tz::UTC)
        {
            if meta.schema > SCHEMA_VERSION {
                return Err(newer());
            }
            if meta.schema < SCHEMA_VERSION {
                return Err(invalid(
                    "this backup has old data that this version can't open",
                ));
            }
        }
        if all.insert(uuid, data).is_some() {
            return Err(invalid(format!("the backup has the id {uuid} twice")));
        }
    }

    let mut ops = Vec::new();
    for (uuid, data) in all {
        // A sync compares these times: the record's own, never now, marked as
        // no more than a guess.
        let at = data.get(MODIFIED).and_then(|m| decode_ts(m));
        let at = at.or(exported).unwrap_or_default() + Duration::nanoseconds(GUESS.into());
        ops.push(Operation::Create { uuid });
        ops.extend(data.into_iter().map(|(property, value)| Operation::Update {
            uuid,
            property,
            old_value: None,
            value: Some(value),
            timestamp: at,
        }));
    }
    Ok(ops)
}

impl<S: Storage> Store<S> {
    /// Brings back what [`Store::export_json`] wrote, into a device that holds
    /// nothing but its settings and never synced. All or nothing, and not
    /// undoable.
    pub(crate) async fn restore_backup(&mut self, json: &str) -> Result<Restored> {
        let ops = read_backup(json)?;
        self.refuse_unless_new().await?;
        if !self.commit_in_place_of_settings(ops).await? {
            // Another process got in between.
            self.refuse_unless_new().await?;
            return Err(invalid("restore needs an empty device"));
        }
        let index = self.index();
        let deleted_tasks = index
            .tasks
            .values()
            .filter(|t| t.status == TaskStatus::Deleted)
            .count();
        Ok(Restored {
            tasks: index.tasks.len() - deleted_tasks,
            lists: index.lists.values().filter(|l| !l.deleted).count(),
            deleted_tasks,
        })
    }

    /// Says why a restore can't go here.
    async fn refuse_unless_new(&mut self) -> Result<()> {
        if !self.holds_only_settings().await? {
            return Err(invalid(
                "this device already has tasks or lists: restore needs an empty device",
            ));
        }
        if self.has_synced().await? {
            return Err(invalid(
                "this device has synced before: restore needs an empty device",
            ));
        }
        Ok(())
    }

    /// Exports all records (tasks including deleted ones, lists, meta) with
    /// their raw TaskChampion keys, sorted by uuid. Read-only.
    pub async fn export_json(&mut self) -> Result<String> {
        let all = self.all_data().await?;
        let mut records: BTreeMap<_, _> = BTreeMap::new();
        for (uuid, data) in all {
            let fields: BTreeMap<String, String> =
                data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut rec = Map::new();
            rec.insert("uuid".into(), Value::String(uuid.to_string()));
            rec.insert("data".into(), json!(fields));
            records.insert(uuid, Value::Object(rec));
        }
        let doc = json!({
            "format": "velvet-backup",
            "version": 1,
            "exported_at": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            "records": records.into_values().collect::<Vec<_>>(),
        });
        serde_json::to_string_pretty(&doc).map_err(|e| VelvetError::Storage(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::Restored;
    use crate::keys::META_UUID;
    use crate::model::{ListKey, NewTask, SortMode};
    use crate::store::Store;
    use crate::test_support::mem_store;
    #[cfg(feature = "native")]
    use crate::test_support::{Account, spawn_velvet_server};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use taskchampion::Operation;
    use taskchampion::storage::inmemory::InMemoryStorage;
    use uuid::Uuid;

    fn task(title: &str, list: ListKey) -> NewTask {
        NewTask {
            list,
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

    async fn exported(s: &mut Store<InMemoryStorage>) -> Value {
        let mut v: Value = serde_json::from_str(&s.export_json().await.unwrap()).unwrap();
        v.as_object_mut().unwrap().remove("exported_at");
        v
    }

    fn record(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn backup(records: Value) -> String {
        json!({ "format": "velvet-backup", "version": 1, "records": records }).to_string()
    }

    #[tokio::test]
    async fn restore_brings_everything_back_as_it_was() {
        let mut a = mem_store(chrono_tz::UTC).await;
        let work = a.create_list("Work").await.unwrap();
        a.create_list("Home").await.unwrap();
        a.move_list(&work, 2).await.unwrap();
        a.set_list_sort(&work, SortMode::Title).await.unwrap();
        a.rename_list(&ListKey::MyTasks, "Inbox").await.unwrap();
        a.set_starred_sort(SortMode::Date).await.unwrap();
        let full = NewTask {
            details: "d".into(),
            starred: true,
            priority: Some("H".into()),
            tags: vec!["errand".into()],
            ..task("full", work.clone())
        };
        let parent = a.add_task(full).await.unwrap();
        let sub = NewTask {
            parent: Some(parent),
            ..task("sub", work)
        };
        let sub = a.add_task(sub).await.unwrap();
        a.complete(sub).await.unwrap();
        let gone = task("gone", ListKey::MyTasks);
        let gone = a.add_task(gone).await.unwrap();
        a.delete_task(gone).await.unwrap();
        // Written by another tool, long ago, with a property Velvet doesn't know.
        let other = Uuid::from_u128(7);
        let props = [
            ("description", "other"),
            ("status", "pending"),
            ("entry", "1600000000"),
            ("modified", "1600000001"),
            ("uda_estimate", "3h"),
        ];
        // And one without `modified`, which gets none.
        let bare = [("description", "bare"), ("status", "pending")];
        a.import_as_new(vec![(other, record(&props))])
            .await
            .unwrap();
        let mut json: Value = serde_json::from_str(&a.export_json().await.unwrap()).unwrap();
        let records = json["records"].as_array_mut().unwrap();
        let bare_id = Uuid::from_u128(8);
        records.push(json!({ "uuid": bare_id, "data": record(&bare) }));
        records.sort_by_key(|r| r["uuid"].as_str().unwrap().to_string());

        let mut b = mem_store(chrono_tz::UTC).await;
        let done = b.restore_backup(&json.to_string()).await.unwrap();
        assert_eq!(
            done,
            Restored {
                tasks: 4,
                lists: 2,
                deleted_tasks: 1
            }
        );
        json.as_object_mut().unwrap().remove("exported_at");
        assert_eq!(exported(&mut b).await, json);
        assert!(!b.undo().await.unwrap());
        // A sync compares the record's own time.
        let ops = b.unsynced_operations().await.unwrap();
        assert!(ops.iter().all(|o| !o.is_undo_point()));
        let at = ops.iter().find_map(|o| match o {
            Operation::Update {
                uuid, timestamp, ..
            } if *uuid == other => Some(*timestamp),
            _ => None,
        });
        assert_eq!(at.unwrap().timestamp(), 1_600_000_001);
    }

    #[tokio::test]
    async fn restore_refuses_a_bad_file_and_changes_nothing() {
        let id = Uuid::from_u128(1);
        let one = json!({ "uuid": id, "data": { "description": "x", "status": "pending" } });
        let settings = |schema: &str| {
            json!({ "uuid": META_UUID, "data": {
                "status": "prio-meta", "velvet_kind": "settings", "velvet_schema": schema } })
        };
        let good = backup(json!([one]));
        let cases = [
            (&good[..good.len() - 3], "not valid JSON, or cut off"),
            ("", "not valid JSON, or cut off"),
            ("[]", "not a Velvet backup"),
            (
                r#"{"format":"some-backup","version":1}"#,
                "not a Velvet backup",
            ),
            (r#"{"format":"velvet-backup"}"#, "not a Velvet backup"),
            (r#"{"format":"velvet-backup","version":2}"#, "newer Velvet"),
            (r#"{"format":"velvet-backup","version":1}"#, "no records"),
            (
                &backup(json!([one, { "uuid": "nope", "data": {} }])),
                "record 2",
            ),
            (
                &backup(json!([{ "uuid": id, "data": { "n": 1 } }])),
                "record 1",
            ),
            (&backup(json!([one, one])), "twice"),
            (&backup(json!([one, settings("4")])), "newer Velvet"),
            (&backup(json!([one, settings("2")])), "old data"),
            (&backup(json!([one, settings("1")])), "old data"),
        ];
        let mut s = mem_store(chrono_tz::UTC).await;
        let before = exported(&mut s).await;
        for (json, want) in cases {
            let err = s.restore_backup(json).await.unwrap_err().to_string();
            assert!(err.contains(want), "{json}: {err}");
            assert_eq!(exported(&mut s).await, before, "{json}");
        }
        // A byte order mark is no damage, and settings are made if none came.
        s.restore_backup(&format!("\u{feff}{good}")).await.unwrap();
        assert_eq!(s.index().meta.schema, 3);
        assert_eq!(s.index().tasks.len(), 1);
    }

    #[tokio::test]
    async fn restore_refuses_a_device_that_is_not_empty() {
        let good = backup(json!([{ "uuid": Uuid::from_u128(1),
            "data": { "description": "x", "status": "pending" } }]));
        let mut s = mem_store(chrono_tz::UTC).await;
        let id = s.add_task(task("mine", ListKey::MyTasks)).await.unwrap();
        // A deleted task counts too.
        s.delete_task(id).await.unwrap();
        let before = exported(&mut s).await;
        let ops = s.unsynced_operations().await.unwrap();
        let err = s.restore_backup(&good).await.unwrap_err().to_string();
        assert!(err.contains("already has tasks or lists"), "{err}");
        // The commit looks again, for what another process added meanwhile.
        let add = vec![Operation::Create {
            uuid: Uuid::from_u128(1),
        }];
        assert!(!s.commit_in_place_of_settings(add).await.unwrap());
        assert_eq!(exported(&mut s).await, before);
        assert_eq!(s.unsynced_operations().await.unwrap(), ops);

        let mut s = mem_store(chrono_tz::UTC).await;
        s.create_list("Mine").await.unwrap();
        let err = s.restore_backup(&good).await.unwrap_err().to_string();
        assert!(err.contains("already has tasks or lists"), "{err}");
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn restore_refuses_a_device_that_synced() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let acct = Account::new(&srv).await;
        let mut s = mem_store(chrono_tz::UTC).await;
        s.sync(&acct.config(false)).await.unwrap();
        let before = exported(&mut s).await;
        let err = s.restore_backup(&backup(json!([]))).await.unwrap_err();
        assert!(err.to_string().contains("has synced before"), "{err}");
        let add = vec![Operation::Create {
            uuid: Uuid::from_u128(1),
        }];
        assert!(!s.commit_in_place_of_settings(add).await.unwrap());
        assert_eq!(exported(&mut s).await, before);
    }

    #[tokio::test]
    async fn export_contains_all_records() {
        let mut s = mem_store(chrono_tz::UTC).await;
        s.create_list("Work").await.unwrap();
        let mk = |t: &str| NewTask {
            list: ListKey::Named("Work".into()),
            parent: None,
            title: t.into(),
            details: "d".into(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        let a = s.add_task(mk("keep")).await.unwrap();
        let b = s.add_task(mk("gone")).await.unwrap();
        s.delete_task(b).await.unwrap();

        let v: Value = serde_json::from_str(&s.export_json().await.unwrap()).unwrap();
        assert_eq!(v["format"], "velvet-backup");
        assert_eq!(v["version"], 1);
        chrono::DateTime::parse_from_rfc3339(v["exported_at"].as_str().unwrap()).unwrap();
        let recs = v["records"].as_array().unwrap();
        // meta + list + 2 tasks (one deleted)
        assert_eq!(recs.len(), 4);
        let uuids: Vec<&str> = recs.iter().map(|r| r["uuid"].as_str().unwrap()).collect();
        let mut sorted = uuids.clone();
        sorted.sort();
        assert_eq!(uuids, sorted);
        let find = |id: &str| recs.iter().find(|r| r["uuid"] == id).unwrap();
        let ra = find(&a.to_string());
        assert_eq!(ra["data"]["description"], "keep");
        assert_eq!(ra["data"]["project"], "Work");
        assert_eq!(ra["data"]["velvet_details"], "d");
        assert_eq!(find(&b.to_string())["data"]["status"], "deleted");
        assert!(recs.iter().any(|r| r["data"]["status"] == "prio-meta"));
        assert!(recs.iter().any(|r| r["data"]["status"] == "prio-list"));
    }
}
