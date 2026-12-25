//! What this device's syncs brought and sent: the versions of the server it has
//! seen, and when each property was last changed.
//!
//! TaskChampion's record of it (the synced operations) isn't kept, as it is slow
//! on IndexedDB (see [`super::tap`]). It is needed only to combine this device
//! with a server that lost some of its history ([`crate::restore`]), so it is
//! kept beside the replica, one entry a sync. A missing or damaged one loses no
//! tasks: a record's own `modified` then stands in for the time of an edit.

use crate::error::Result;
#[cfg(any(feature = "native", target_arch = "wasm32"))]
use crate::error::VelvetError;
use crate::keys::{MODIFIED, decode_ts};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use taskchampion::Operation;
use uuid::Uuid;

/// Stands for every property a snapshot brought: the record was last changed
/// then, so none of them later.
const ANY: &str = "";

/// Above this many bytes the entries are put together into one, of at most half
/// of it.
const COMPACT_AT: usize = 4 * 1024 * 1024;

/// How many of the latest versions a compacted journal keeps.
const KEEP_VERSIONS: usize = 5_000;

/// One sync.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// The versions it pulled and sent, oldest first.
    #[serde(rename = "v")]
    versions: Vec<Uuid>,
    /// It started from a snapshot, so earlier versions were seen too.
    #[serde(rename = "s", default, skip_serializing_if = "std::ops::Not::not")]
    from_snapshot: bool,
    /// When properties were changed (nanoseconds), by record.
    #[serde(rename = "t")]
    times: BTreeMap<Uuid, BTreeMap<i64, Vec<String>>>,
}

impl Entry {
    /// `ops` in the order they took effect; `floors` holds the `modified` of
    /// each record a snapshot brought.
    pub(crate) fn new(
        versions: Vec<Uuid>,
        ops: &[&Operation],
        floors: Vec<(Uuid, Option<String>)>,
    ) -> Entry {
        let mut last: HashMap<(Uuid, &str), i64> = HashMap::new();
        for op in ops {
            if let Operation::Update {
                uuid,
                property,
                timestamp,
                ..
            } = op
            {
                last.insert((*uuid, property), nanos(*timestamp));
            }
        }
        let changed: HashSet<Uuid> = last.keys().map(|(u, _)| *u).collect();
        let mut times: BTreeMap<Uuid, BTreeMap<i64, Vec<String>>> = BTreeMap::new();
        for ((uuid, property), at) in last {
            let of = times.entry(uuid).or_default().entry(at).or_default();
            of.push(property.to_string());
        }
        let mut from_snapshot = false;
        for (uuid, modified) in floors {
            // Replaying versions writes records too, all of them by operations.
            if changed.contains(&uuid) && !ops.is_empty() {
                continue;
            }
            from_snapshot = true;
            let at = modified.as_deref().and_then(decode_ts).unwrap_or_default();
            let of = times.entry(uuid).or_default().entry(nanos(at)).or_default();
            of.push(ANY.to_string());
        }
        Entry {
            versions,
            from_snapshot,
            times,
        }
    }
}

fn nanos(at: DateTime<Utc>) -> i64 {
    at.timestamp_nanos_opt().unwrap_or_default()
}

/// All entries, put together.
#[derive(Debug, Default)]
pub(crate) struct Journal {
    versions: HashMap<Uuid, usize>,
    /// The entries that end with this version: nothing in them is later.
    ends: HashSet<Uuid>,
    times: HashMap<(Uuid, String), (i64, usize)>,
    from_snapshot: bool,
}

/// When a property was last changed here, as far as the journal knows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Changed {
    At(DateTime<Utc>),
    /// At this time or before.
    By(DateTime<Utc>),
}

impl Journal {
    pub(crate) fn new(entries: &[Entry]) -> Journal {
        let mut j = Journal::default();
        for (n, e) in entries.iter().enumerate() {
            j.versions.extend(e.versions.iter().map(|v| (*v, n)));
            j.ends.extend(e.versions.last());
            j.from_snapshot |= e.from_snapshot;
            for (uuid, at) in &e.times {
                for (at, properties) in at {
                    for p in properties {
                        j.times.insert((*uuid, p.clone()), (*at, n));
                    }
                }
            }
        }
        j
    }

    pub(crate) fn saw(&self, version: Uuid) -> bool {
        self.versions.contains_key(&version)
    }

    /// Every version up to the last one seen is in here.
    pub(crate) fn is_whole(&self) -> bool {
        !self.versions.is_empty() && !self.from_snapshot
    }

    pub(crate) fn changed(&self, uuid: Uuid, property: &str) -> Option<Changed> {
        let at = |p: &str| {
            let (at, _) = self.times.get(&(uuid, p.to_string()))?;
            Some(DateTime::from_timestamp_nanos(*at))
        };
        at(property)
            .map(Changed::At)
            .or_else(|| at(ANY).map(Changed::By))
    }

    /// The properties it has a time for, by record.
    pub(crate) fn properties(&self) -> impl Iterator<Item = (Uuid, &str)> {
        let known = self.times.keys().map(|(u, p)| (*u, p.as_str()));
        known.filter(|(_, p)| *p != ANY)
    }

    /// Whether `property` may have been changed after `version` was seen.
    pub(crate) fn changed_after(&self, uuid: Uuid, property: &str, version: Uuid) -> bool {
        let Some((_, entry)) = self.times.get(&(uuid, property.to_string())) else {
            return false;
        };
        match self.versions.get(&version) {
            Some(seen) if entry == seen => !self.ends.contains(&version),
            Some(seen) => entry > seen,
            None => true,
        }
    }
}

/// One entry in place of `entries`, no longer than `limit` bytes (about):
/// without the oldest versions and the earliest times.
fn compact(entries: &[Entry], limit: usize) -> Entry {
    let mut versions: Vec<Uuid> = entries.iter().flat_map(|e| e.versions.clone()).collect();
    versions.drain(..versions.len().saturating_sub(KEEP_VERSIONS));
    let j = Journal::new(entries);
    let mut times: Vec<((Uuid, String), i64)> =
        j.times.into_iter().map(|(k, (at, _))| (k, at)).collect();
    times.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let mut room = limit.saturating_sub(versions.len() * 40);
    let mut kept: BTreeMap<Uuid, BTreeMap<i64, Vec<String>>> = BTreeMap::new();
    for ((uuid, property), at) in times {
        let size = property.len() + 64;
        if size > room {
            break;
        }
        room -= size;
        let of = kept.entry(uuid).or_default().entry(at).or_default();
        of.push(property);
    }
    Entry {
        versions,
        from_snapshot: entries.iter().any(|e| e.from_snapshot),
        times: kept,
    }
}

/// Where the entries are kept: beside the replica, never in it.
#[derive(Debug, Clone, Default)]
pub(crate) enum Slot {
    /// With the store, for its lifetime.
    #[default]
    Memory,
    /// A file with one entry a line.
    #[cfg(feature = "native")]
    File(std::path::PathBuf),
    /// An IndexedDB database of its own.
    #[cfg(target_arch = "wasm32")]
    Idb(String),
}

impl Slot {
    /// Adds `new` to what is kept. `false` when there is nowhere to.
    pub(crate) async fn add(&self, new: &[Entry]) -> Result<bool> {
        match self {
            Slot::Memory => Ok(false),
            #[cfg(feature = "native")]
            Slot::File(path) => {
                use std::io::Write;
                // The line break in front ends a line cut short by a crash.
                let text: String = new.iter().map(|e| format!("\n{}\n", json(e))).collect();
                let mut f = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(path)
                    .map_err(|e| io(path, e))?;
                f.write_all(text.as_bytes()).map_err(|e| io(path, e))?;
                let size = f.metadata().map_err(|e| io(path, e))?.len();
                drop(f);
                if size as usize > COMPACT_AT {
                    let one = compact(&self.read().await?, COMPACT_AT / 2);
                    let tmp = path.with_extension("tmp");
                    std::fs::write(&tmp, format!("{}\n", json(&one))).map_err(|e| io(&tmp, e))?;
                    std::fs::rename(&tmp, path).map_err(|e| io(path, e))?;
                }
                Ok(true)
            }
            #[cfg(target_arch = "wasm32")]
            Slot::Idb(name) => {
                let lines: Vec<String> = new.iter().map(json).collect();
                if idb_journal::add(name, &lines, false).await? > COMPACT_ENTRIES {
                    let one = compact(&self.read().await?, COMPACT_AT / 2);
                    idb_journal::add(name, &[json(&one)], true).await?;
                }
                Ok(true)
            }
        }
    }

    /// What is kept, without what can't be read.
    pub(crate) async fn read(&self) -> Result<Vec<Entry>> {
        match self {
            Slot::Memory => Ok(Vec::new()),
            #[cfg(feature = "native")]
            Slot::File(path) => match std::fs::read(path) {
                Ok(b) => Ok(parse(String::from_utf8_lossy(&b).lines())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(e) => Err(io(path, e)),
            },
            #[cfg(target_arch = "wasm32")]
            Slot::Idb(name) => {
                let lines = idb_journal::read(name).await?;
                Ok(parse(lines.iter().map(String::as_str)))
            }
        }
    }

    /// For a replica that starts over.
    pub(crate) async fn clear(&self) -> Result<()> {
        match self {
            Slot::Memory => Ok(()),
            #[cfg(feature = "native")]
            Slot::File(path) => match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(path, e)),
                _ => Ok(()),
            },
            #[cfg(target_arch = "wasm32")]
            Slot::Idb(name) => idb_journal::add(name, &[], true).await.map(|_| ()),
        }
    }
}

#[cfg(any(feature = "native", target_arch = "wasm32"))]
fn json(e: &Entry) -> String {
    serde_json::to_string(e).expect("a journal entry serializes")
}

#[cfg(any(feature = "native", target_arch = "wasm32"))]
fn parse<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Entry> {
    lines.filter_map(|l| serde_json::from_str(l).ok()).collect()
}

#[cfg(feature = "native")]
fn io(path: &std::path::Path, e: std::io::Error) -> VelvetError {
    VelvetError::Storage(format!("sync journal {}: {e}", path.display()))
}

/// How many syncs are kept apart in a browser.
#[cfg(target_arch = "wasm32")]
const COMPACT_ENTRIES: usize = 500;

#[cfg(target_arch = "wasm32")]
mod idb_journal {
    use super::{Result, VelvetError};
    use wasm_bindgen::JsValue;

    const STORE: &str = "syncs";

    fn fail(e: idb::Error) -> VelvetError {
        VelvetError::Storage(format!("IndexedDB sync journal: {e}"))
    }

    async fn open(name: &str) -> std::result::Result<idb::Database, idb::Error> {
        let mut req = idb::Factory::new()?.open(name, Some(1))?;
        req.on_upgrade_needed(|ev| {
            use idb::event::DatabaseEvent;
            if let Ok(db) = ev.database() {
                let mut params = idb::ObjectStoreParams::new();
                params.auto_increment(true);
                let _ = db.create_object_store(STORE, params);
            }
        });
        req.await
    }

    /// Adds `lines`, in place of the others with `alone`; returns how many
    /// there are.
    pub(super) async fn add(name: &str, lines: &[String], alone: bool) -> Result<usize> {
        let db = open(name).await.map_err(fail)?;
        let done = async {
            let tx = db.transaction(&[STORE], idb::TransactionMode::ReadWrite)?;
            let store = tx.object_store(STORE)?;
            if alone {
                store.clear()?.await?;
            }
            for l in lines {
                store.add(&JsValue::from_str(l), None)?.await?;
            }
            let count = store.count(None)?.await?;
            tx.await?;
            Ok::<_, idb::Error>(count as usize)
        }
        .await;
        db.close();
        done.map_err(fail)
    }

    pub(super) async fn read(name: &str) -> Result<Vec<String>> {
        let db = open(name).await.map_err(fail)?;
        let got = async {
            let tx = db.transaction(&[STORE], idb::TransactionMode::ReadOnly)?;
            let all = tx.object_store(STORE)?.get_all(None, None)?.await?;
            tx.await?;
            Ok::<_, idb::Error>(all)
        }
        .await;
        db.close();
        let all = got.map_err(fail)?;
        Ok(all.iter().filter_map(|v| v.as_string()).collect())
    }
}

/// The `modified` of a record as it is stored.
pub(crate) fn modified_of(task: &taskchampion::storage::TaskMap) -> Option<String> {
    task.get(MODIFIED).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(uuid: Uuid, property: &str, at: i64) -> Operation {
        Operation::Update {
            uuid,
            property: property.into(),
            old_value: None,
            value: Some("v".into()),
            timestamp: DateTime::from_timestamp(at, 0).unwrap(),
        }
    }

    fn entry(version: u128, ops: &[Operation]) -> Entry {
        let ops: Vec<&Operation> = ops.iter().collect();
        Entry::new(vec![Uuid::from_u128(version)], &ops, vec![])
    }

    #[test]
    fn the_last_operation_counts() {
        let t = Uuid::from_u128(9);
        let j = Journal::new(&[
            entry(1, &[update(t, "a", 10), update(t, "a", 5)]),
            entry(2, &[update(t, "b", 7)]),
        ]);
        let at = |s| Some(Changed::At(DateTime::from_timestamp(s, 0).unwrap()));
        assert_eq!(j.changed(t, "a"), at(5));
        assert_eq!(j.changed(t, "b"), at(7));
        assert_eq!(j.changed(t, "c"), None);
        let v1 = Uuid::from_u128(1);
        assert!(!j.changed_after(t, "a", v1) && j.changed_after(t, "b", v1));
        assert!(j.is_whole());
    }

    #[test]
    fn a_snapshot_gives_the_latest_time_there_can_be() {
        let t = Uuid::from_u128(9);
        let e = Entry::new(vec![t], &[], vec![(t, Some("30".into()))]);
        let j = Journal::new(&[e]);
        let by = Changed::By(DateTime::from_timestamp(30, 0).unwrap());
        assert_eq!(j.changed(t, "anything"), Some(by));
        assert!(!j.is_whole());
    }

    #[test]
    fn compacting_keeps_the_latest() {
        let t = Uuid::from_u128(9);
        let entries: Vec<Entry> = (0..50)
            .map(|n| entry(n, &[update(t, &format!("p{n}"), n as i64)]))
            .collect();
        let one = compact(&entries, 50 * 40 + 10 * 70);
        let j = Journal::new(std::slice::from_ref(&one));
        assert_eq!(one.versions.len(), 50);
        assert!(j.changed(t, "p49").is_some() && j.changed(t, "p0").is_none());
        // Together, nothing is known to be from before one of its versions.
        assert!(j.changed_after(t, "p49", Uuid::from_u128(3)));
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_line_cut_short_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync-journal.jsonl");
        let slot = Slot::File(path.clone());
        assert!(slot.read().await.unwrap().is_empty());
        let e = |n| entry(n, &[update(Uuid::from_u128(9), "a", n as i64)]);
        slot.add(&[e(1)]).await.unwrap();
        let mut text = std::fs::read(&path).unwrap();
        text.extend_from_slice(b"\n{\"v\":[\"0000");
        std::fs::write(&path, text).unwrap();
        slot.add(&[e(2)]).await.unwrap();
        assert_eq!(slot.read().await.unwrap(), [e(1), e(2)]);
        slot.clear().await.unwrap();
        assert!(slot.read().await.unwrap().is_empty());
        slot.clear().await.unwrap();
    }
}
