//! Full JSON export of every stored record.

use crate::error::{Result, VelvetError};
use crate::store::Store;
use chrono::{SecondsFormat, Utc};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use taskchampion::storage::Storage;

impl<S: Storage> Store<S> {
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
    use crate::model::{ListKey, NewTask};
    use crate::test_support::mem_store;
    use serde_json::Value;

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
