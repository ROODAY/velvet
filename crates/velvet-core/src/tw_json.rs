//! Taskwarrior JSON: `task export` format out, `task import` format in.
//!
//! Export holds tasks only (no Velvet list or settings records, no deleted
//! tasks). `id` and `urgency`, which Taskwarrior computes on the fly, are
//! left out: Velvet cannot compute either faithfully.

use crate::error::{Result, VelvetError};
use crate::keys::{
    self, DEP_PREFIX, DEPENDS, KIND, META_UUID, STATUS, STATUS_LIST, STATUS_META, TAG_PREFIX,
};
use crate::store::Store;
use chrono::{DateTime, NaiveDateTime, Utc};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use taskchampion::storage::Storage;
use taskchampion::{Operations, TaskData};
use uuid::Uuid;

/// What importing a Taskwarrior export would do.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct TwImportPreview {
    /// Tasks whose uuid isn't here yet; the import adds them.
    pub new_tasks: usize,
    /// Tasks whose uuid is here already (or repeats earlier in the file); left unchanged.
    pub already_present: usize,
    /// One line per entry that could not be read: its index (from 0) and why.
    pub unreadable: Vec<String>,
}

/// Taskwarrior's date attributes: `YYYYMMDDTHHMMSSZ` in JSON, unix seconds in storage.
const DATE_KEYS: [&str; 8] = [
    "due",
    "until",
    "wait",
    "entry",
    "end",
    "start",
    "scheduled",
    "modified",
];
/// The attributes `task export` prints as JSON numbers (`velvet_nag` with
/// the settings `velvet taskwarrior` writes).
const NUMBER_KEYS: [&str; 2] = ["imask", keys::NAG];
const TW_DATE: &str = "%Y%m%dT%H%M%SZ";
const ANNOTATION_PREFIX: &str = "annotation_";

fn fmt_secs(s: &str) -> Option<String> {
    let t = keys::decode_ts(s)?;
    Some(t.format(TW_DATE).to_string())
}

fn parse_date(s: &str) -> Option<String> {
    let n = NaiveDateTime::parse_from_str(s, TW_DATE).ok()?;
    Some(keys::encode_ts(DateTime::<Utc>::from_naive_utc_and_offset(
        n, Utc,
    )))
}

fn is_velvet_record(map: &BTreeMap<String, String>) -> bool {
    map.contains_key(KIND)
        || matches!(
            map.get(STATUS).map(String::as_str),
            Some(STATUS_LIST) | Some(STATUS_META)
        )
}

/// One stored task as a `task export` object.
fn task_to_json(uuid: Uuid, map: &BTreeMap<String, String>) -> Value {
    let mut obj = Map::new();
    let mut tags = Vec::new();
    let mut annotations: Vec<(i64, String, String)> = Vec::new();
    let mut deps: Vec<String> = Vec::new();
    let mut dep_marks: Vec<String> = Vec::new();
    for (k, v) in map {
        if let Some(t) = k.strip_prefix(TAG_PREFIX) {
            tags.push(Value::String(t.to_string()));
        } else if let Some(ts) = k.strip_prefix(ANNOTATION_PREFIX) {
            if let (Ok(n), Some(entry)) = (ts.parse::<i64>(), fmt_secs(ts)) {
                annotations.push((n, entry, v.clone()));
            } else {
                obj.insert(k.clone(), Value::String(v.clone()));
            }
        } else if let Some(u) = k.strip_prefix(DEP_PREFIX) {
            dep_marks.push(u.to_string());
        } else if k == DEPENDS {
            deps.extend(v.split(',').filter(|s| !s.is_empty()).map(str::to_string));
        } else if DATE_KEYS.contains(&k.as_str()) {
            obj.insert(
                k.clone(),
                Value::String(fmt_secs(v).unwrap_or_else(|| v.clone())),
            );
        } else if NUMBER_KEYS.contains(&k.as_str()) && v.parse::<i64>().is_ok() {
            obj.insert(k.clone(), Value::from(v.parse::<i64>().unwrap()));
        } else {
            obj.insert(k.clone(), Value::String(v.clone()));
        }
    }
    for m in dep_marks {
        if !deps.contains(&m) {
            deps.push(m);
        }
    }
    annotations.sort();
    obj.insert("uuid".into(), Value::String(uuid.to_string()));
    if !annotations.is_empty() {
        obj.insert(
            "annotations".into(),
            Value::Array(
                annotations
                    .into_iter()
                    .map(|(_, entry, description)| {
                        let mut a = Map::new();
                        a.insert("entry".into(), Value::String(entry));
                        a.insert("description".into(), Value::String(description));
                        Value::Object(a)
                    })
                    .collect(),
            ),
        );
    }
    if !tags.is_empty() {
        obj.insert("tags".into(), Value::Array(tags));
    }
    if !deps.is_empty() {
        obj.insert(
            "depends".into(),
            Value::Array(deps.into_iter().map(Value::String).collect()),
        );
    }
    Value::Object(obj)
}

fn bad(i: usize, why: &str) -> String {
    format!("index {i}: {why}")
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// One `task export` object as a uuid and TaskChampion's key/value map.
fn json_to_task(entry: &Value) -> std::result::Result<(Uuid, Vec<(String, String)>), String> {
    let Value::Object(obj) = entry else {
        return Err("not an object".into());
    };
    let uuid = match obj.get("uuid") {
        None => return Err("no uuid".into()),
        Some(Value::String(s)) => Uuid::parse_str(s).map_err(|_| format!("bad uuid {s:?}"))?,
        Some(_) => return Err("bad uuid".into()),
    };
    if uuid == META_UUID {
        return Err("a Velvet record".into());
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in obj {
        match k.as_str() {
            // Computed by Taskwarrior on each export.
            "uuid" | "id" | "urgency" => {}
            _ if v.is_null() => {}
            "tags" => {
                let Value::Array(a) = v else {
                    return Err("tags is not an array".into());
                };
                for t in a {
                    let Value::String(t) = t else {
                        return Err("a tag is not text".into());
                    };
                    out.push((format!("{TAG_PREFIX}{t}"), String::new()));
                }
            }
            "annotations" => {
                let Value::Array(a) = v else {
                    return Err("annotations is not an array".into());
                };
                for an in a {
                    let (Some(Value::String(e)), Some(Value::String(d))) =
                        (an.get("entry"), an.get("description"))
                    else {
                        return Err("an annotation lacks entry or description".into());
                    };
                    let ts = parse_date(e).ok_or_else(|| format!("bad annotation date {e:?}"))?;
                    out.push((format!("{ANNOTATION_PREFIX}{ts}"), d.clone()));
                }
            }
            "depends" => {
                let ids: Vec<String> = match v {
                    Value::Array(a) => a
                        .iter()
                        .map(|x| match x {
                            Value::String(s) => Ok(s.clone()),
                            _ => Err("a dependency is not text".to_string()),
                        })
                        .collect::<std::result::Result<_, _>>()?,
                    Value::String(s) => s
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect(),
                    _ => return Err("depends is not an array".into()),
                };
                for d in &ids {
                    Uuid::parse_str(d).map_err(|_| format!("bad dependency {d:?}"))?;
                    out.push((format!("{DEP_PREFIX}{d}"), "x".into()));
                }
                if !ids.is_empty() {
                    out.push((DEPENDS.into(), ids.join(",")));
                }
            }
            key if DATE_KEYS.contains(&key) => {
                let s = scalar(v).ok_or_else(|| format!("{key} is not a date"))?;
                let ts = parse_date(&s).ok_or_else(|| format!("bad {key} date {s:?}"))?;
                out.push((key.to_string(), ts));
            }
            key => {
                let s = scalar(v).ok_or_else(|| format!("{key} is not text or a number"))?;
                out.push((key.to_string(), s));
            }
        }
    }
    let map: BTreeMap<String, String> = out.iter().cloned().collect();
    if is_velvet_record(&map) {
        return Err("a Velvet record".into());
    }
    Ok((uuid, out))
}

impl<S: Storage> Store<S> {
    /// Every task that isn't deleted, as a JSON array in `task export` format
    /// (one object per line, oldest first). Read-only.
    pub async fn export_taskwarrior(&mut self) -> Result<String> {
        let all = self.all_data().await?;
        let mut rows: Vec<(String, Uuid, Value)> = Vec::new();
        for (uuid, data) in all {
            let map: BTreeMap<String, String> =
                data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            if uuid == META_UUID
                || is_velvet_record(&map)
                || map.get(STATUS).map(String::as_str) == Some("deleted")
            {
                continue;
            }
            let entry = map.get("entry").cloned().unwrap_or_default();
            let entry_n = entry.parse::<i64>().unwrap_or(0);
            rows.push((format!("{entry_n:020}"), uuid, task_to_json(uuid, &map)));
        }
        rows.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        let lines: Vec<String> = rows
            .into_iter()
            .map(|(_, _, v)| {
                serde_json::to_string(&v).map_err(|e| VelvetError::Storage(e.to_string()))
            })
            .collect::<Result<_>>()?;
        Ok(if lines.is_empty() {
            "[]".to_string()
        } else {
            format!("[\n{}\n]", lines.join(",\n"))
        })
    }

    /// Adds the tasks of a `task export` array whose uuid isn't stored yet,
    /// with every key they carry (as one undo step); stored tasks are never
    /// touched. With `apply` false, only counts. Fails when `json` is not an array.
    pub async fn import_taskwarrior(&mut self, json: &str, apply: bool) -> Result<TwImportPreview> {
        let doc: Value = serde_json::from_str(json)
            .map_err(|e| VelvetError::InvalidInput(format!("not Taskwarrior JSON: {e}")))?;
        let Value::Array(items) = doc else {
            return Err(VelvetError::InvalidInput(
                "not Taskwarrior JSON: expected an array of tasks".into(),
            ));
        };
        let present: HashSet<Uuid> = self.all_data().await?.into_keys().collect();
        let mut seen: HashSet<Uuid> = HashSet::new();
        let mut preview = TwImportPreview::default();
        let mut ops: Operations = self.begin();
        for (i, item) in items.iter().enumerate() {
            match json_to_task(item) {
                Err(why) => preview.unreadable.push(bad(i, &why)),
                Ok((uuid, fields)) => {
                    if present.contains(&uuid) || !seen.insert(uuid) {
                        preview.already_present += 1;
                        continue;
                    }
                    preview.new_tasks += 1;
                    if apply {
                        let mut data = TaskData::create(uuid, &mut ops);
                        for (k, v) in fields {
                            data.update(k, Some(v), &mut ops);
                        }
                    }
                }
            }
        }
        if apply {
            self.commit_import(ops).await?;
        }
        Ok(preview)
    }
}

#[cfg(test)]
mod tests {
    use crate::keys::{META_UUID, STATUS_LIST};
    use crate::model::{ListKey, NewTask, When};
    use crate::test_support::mem_store;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;
    use taskchampion::storage::Storage;
    use taskchampion::{Operations, TaskData};
    use uuid::Uuid;

    type Map = BTreeMap<String, String>;

    fn u(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    async fn put<S: Storage>(s: &mut crate::store::Store<S>, id: Uuid, pairs: &[(&str, &str)]) {
        let mut ops: Operations = s.begin();
        let mut d = TaskData::create(id, &mut ops);
        for (k, v) in pairs {
            d.update(*k, Some(v.to_string()), &mut ops);
        }
        s.commit(ops).await.unwrap();
    }

    async fn maps<S: Storage>(s: &mut crate::store::Store<S>) -> BTreeMap<Uuid, Map> {
        s.all_data()
            .await
            .unwrap()
            .into_iter()
            .filter(|(id, _)| *id != META_UUID)
            .map(|(id, d)| (id, d.iter().map(|(k, v)| (k.clone(), v.clone())).collect()))
            .collect()
    }

    /// 2023-11-14T22:13:20Z
    const T1: &str = "1700000000";
    const T1_TW: &str = "20231114T221320Z";

    async fn fixture() -> crate::store::Store<taskchampion::storage::inmemory::InMemoryStorage> {
        let mut s = mem_store(chrono_tz::UTC).await;
        put(
            &mut s,
            u(1),
            &[
                ("description", "write"),
                ("status", "pending"),
                ("entry", T1),
                ("modified", "1700000100"),
                ("due", "1700086400"),
                ("scheduled", "1700172800"),
                ("priority", "H"),
                ("project", "P"),
                ("est", "3h"),
                ("tag_home", ""),
                ("tag_next", ""),
                ("annotation_1700000500", "called"),
                ("imask", "2"),
            ],
        )
        .await;
        put(
            &mut s,
            u(2),
            &[
                ("description", "second"),
                ("status", "pending"),
                ("entry", "1700000010"),
                ("modified", "1700000100"),
                (&format!("dep_{}", u(1)), "x"),
                ("depends", &u(1).to_string()),
            ],
        )
        .await;
        s
    }

    #[tokio::test]
    async fn export_matches_task_export_shape() {
        let mut s = fixture().await;
        let out = s.export_taskwarrior().await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let want = json!([
            {
                "description": "write", "status": "pending",
                "uuid": u(1).to_string(),
                "entry": T1_TW, "modified": "20231114T221500Z",
                "due": "20231115T221320Z", "scheduled": "20231116T221320Z",
                "priority": "H", "project": "P", "est": "3h", "imask": 2,
                "tags": ["home", "next"],
                "annotations": [{"entry": "20231114T222140Z", "description": "called"}]
            },
            {
                "description": "second", "status": "pending",
                "uuid": u(2).to_string(),
                "entry": "20231114T221330Z", "modified": "20231114T221500Z",
                "depends": [u(1).to_string()]
            }
        ]);
        assert_eq!(v, want);
        assert!(out.starts_with("[\n{"), "one task per line: {out}");
    }

    #[tokio::test]
    async fn keep_reminding_is_a_number_both_ways() {
        let mut a = mem_store(chrono_tz::UTC).await;
        let id = a
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: "pills".into(),
                details: String::new(),
                when: Some(When::At(crate::test_support::now())),
                deadline: None,
                starred: false,
                repeat: None,
                nag: Some(15),
                priority: Some("H".into()),
                tags: vec![],
            })
            .await
            .unwrap();
        let out = a.export_taskwarrior().await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v[0]["velvet_nag"], 15);
        let mut b = mem_store(chrono_tz::UTC).await;
        b.import_taskwarrior(&out, true).await.unwrap();
        let t = b.index().task(id).cloned().unwrap();
        assert_eq!((t.nag, t.priority.as_deref()), (Some(15), Some("H")));
    }

    #[tokio::test]
    async fn export_excludes_records_and_deleted() {
        let mut s = mem_store(chrono_tz::UTC).await;
        s.create_list("Work").await.unwrap();
        let mk = |t: &str| NewTask {
            list: ListKey::Named("Work".into()),
            parent: None,
            title: t.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        let keep = s.add_task(mk("keep")).await.unwrap();
        let gone = s.add_task(mk("gone")).await.unwrap();
        s.delete_task(gone).await.unwrap();
        let v: Value = serde_json::from_str(&s.export_taskwarrior().await.unwrap()).unwrap();
        let a = v.as_array().unwrap();
        assert_eq!(a.len(), 1, "{v}");
        assert_eq!(a[0]["uuid"], keep.to_string());
        assert!(a[0].get("id").is_none() && a[0].get("urgency").is_none());
        assert!(
            !v.to_string().contains(STATUS_LIST) && !v.to_string().contains("velvet_kind"),
            "{v}"
        );
        // An empty store exports an empty array.
        let mut e = mem_store(chrono_tz::UTC).await;
        assert_eq!(e.export_taskwarrior().await.unwrap(), "[]");
    }

    #[tokio::test]
    async fn import_round_trip() {
        let mut a = fixture().await;
        let out = a.export_taskwarrior().await.unwrap();
        let mut b = mem_store(chrono_tz::UTC).await;
        let p = b.import_taskwarrior(&out, true).await.unwrap();
        assert_eq!((p.new_tasks, p.already_present), (2, 0));
        assert!(p.unreadable.is_empty());
        assert_eq!(maps(&mut a).await, maps(&mut b).await);
        // One undo point.
        assert!(b.undo().await.unwrap());
        assert!(maps(&mut b).await.is_empty());
    }

    #[tokio::test]
    async fn import_twice_no_duplicates() {
        let mut a = fixture().await;
        let out = a.export_taskwarrior().await.unwrap();
        let mut b = mem_store(chrono_tz::UTC).await;
        b.import_taskwarrior(&out, true).await.unwrap();
        let before = maps(&mut b).await;
        let p = b.import_taskwarrior(&out, false).await.unwrap();
        assert_eq!((p.new_tasks, p.already_present), (0, 2));
        let p = b.import_taskwarrior(&out, true).await.unwrap();
        assert_eq!((p.new_tasks, p.already_present), (0, 2));
        assert_eq!(maps(&mut b).await, before);
    }

    #[tokio::test]
    async fn import_leaves_present_uuids_unchanged() {
        let mut s = fixture().await;
        let before = maps(&mut s).await;
        let json = json!([{"uuid": u(1).to_string(), "description": "other", "status": "pending"}]);
        let p = s.import_taskwarrior(&json.to_string(), true).await.unwrap();
        assert_eq!((p.new_tasks, p.already_present), (0, 1));
        assert_eq!(maps(&mut s).await, before);
    }

    #[tokio::test]
    async fn import_reports_unreadable() {
        let mut s = mem_store(chrono_tz::UTC).await;
        let json = json!([
            {"uuid": u(5).to_string(), "description": "ok", "status": "pending", "id": 4, "urgency": 1.5},
            {"description": "no uuid"},
            "text",
            {"uuid": u(6).to_string(), "due": "tomorrow"}
        ]);
        let p = s.import_taskwarrior(&json.to_string(), true).await.unwrap();
        assert_eq!((p.new_tasks, p.already_present), (1, 0));
        assert_eq!(p.unreadable.len(), 3, "{:?}", p.unreadable);
        assert!(p.unreadable[0].starts_with("index 1:"));
        assert!(p.unreadable[1].starts_with("index 2:"));
        assert!(p.unreadable[2].starts_with("index 3:"));
        let m = maps(&mut s).await;
        assert_eq!(m.len(), 1);
        assert!(!m[&u(5)].contains_key("id") && !m[&u(5)].contains_key("urgency"));
        assert!(s.import_taskwarrior("{}", true).await.is_err());
        assert!(s.import_taskwarrior("nope", true).await.is_err());
    }
}
