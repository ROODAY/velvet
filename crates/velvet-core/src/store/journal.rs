//! What this device's syncs brought and sent: the versions of the server it has
//! seen, and when each property was last changed.
//!
//! TaskChampion's record of it (the synced operations) isn't kept, as it is slow
//! on IndexedDB (see [`super::tap`]). It is needed only to combine this device
//! with a server that lost some of its history ([`crate::restore`]), so it is
//! kept beside the replica, one entry a sync.
//!
//! Each entry says which version it goes on from. Where that isn't the last one
//! of the entry before it (a sync stopped before it was noted, a damaged line,
//! a journal that was lost), nothing from before is trusted: a change that isn't
//! in here would be missed. What is missing at the start, also on a device that
//! started from a snapshot, is read from the server afterwards
//! ([`super::Store::read_earlier`]). Until then a record's own `modified` stands
//! in for the time of an edit.

use crate::error::Result;
#[cfg(any(feature = "native", target_arch = "wasm32"))]
use crate::error::VelvetError;
use crate::keys::STATUS;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use taskchampion::Operation;
use uuid::Uuid;

/// Above this many bytes the entries are put together, without the times that a
/// later one replaced.
#[cfg(feature = "native")]
const COMPACT_AT: usize = 4 * 1024 * 1024;

/// How many accounts it keeps, this one included (see [`Journal::before`]).
const KEEP_ACCOUNTS: usize = 4;

/// One sync, or versions read afterwards.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// The account's client id, which a replaced key changes.
    #[serde(rename = "a", default, skip_serializing_if = "Option::is_none")]
    pub(crate) account: Option<Uuid>,
    /// The version it goes on from.
    #[serde(rename = "p")]
    pub(crate) parent: Uuid,
    /// The versions it pulled and sent, oldest first.
    #[serde(rename = "v")]
    pub(crate) versions: Vec<Uuid>,
    /// From before the first sync noted here ([`super::Store::read_earlier`]).
    #[serde(rename = "e", default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) earlier: bool,
    /// Not a sync: an upload this device began, while it had the account
    /// `account`.
    #[serde(rename = "u", default, skip_serializing_if = "Option::is_none")]
    pub(crate) upload: Option<Upload>,
    /// When properties were changed (nanoseconds), by record.
    #[serde(rename = "t")]
    times: BTreeMap<Uuid, BTreeMap<i64, Vec<String>>>,
}

/// An upload of all this device has to an account without tasks. The device
/// itself stays as it is until the account has everything, so only this says
/// that the part of it that is there already is this device's own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Upload {
    /// The first version sent has it ([`crate::restore::signed`]).
    pub(crate) id: Uuid,
    /// The client id of the account it goes to.
    pub(crate) to: Uuid,
}

/// What an operation did, for the journal.
pub(crate) enum Did<'a> {
    Set(Uuid, &'a str, DateTime<Utc>),
    Removed(Uuid),
}

impl<'a> Did<'a> {
    pub(crate) fn of(op: &'a Operation) -> Option<Did<'a>> {
        match op {
            Operation::Update {
                uuid,
                property,
                timestamp,
                ..
            } => Some(Did::Set(*uuid, property, *timestamp)),
            Operation::Delete { uuid, .. } => Some(Did::Removed(*uuid)),
            Operation::Create { .. } | Operation::UndoPoint => None,
        }
    }
}

impl Entry {
    /// `did` in the order it took effect.
    pub(crate) fn new<'a>(
        account: Option<Uuid>,
        parent: Uuid,
        versions: Vec<Uuid>,
        did: impl Iterator<Item = Did<'a>>,
    ) -> Entry {
        let mut last: HashMap<Uuid, HashMap<&str, i64>> = HashMap::new();
        for d in did {
            match d {
                Did::Set(uuid, property, at) => {
                    let at = at.timestamp_nanos_opt().unwrap_or_default();
                    last.entry(uuid).or_default().insert(property, at);
                }
                // Nothing says when, but it was deleted before.
                Did::Removed(uuid) => {
                    if let Some(of) = last.get_mut(&uuid) {
                        of.retain(|property, _| *property == STATUS);
                    }
                }
            }
        }
        let all = last
            .iter()
            .flat_map(|(uuid, of)| of.iter().map(|(p, at)| (*uuid, *p, *at)));
        Entry {
            account,
            parent,
            versions,
            earlier: false,
            upload: None,
            times: grouped(all),
        }
    }

    /// Notes that `upload` begins, while the device has the account `account`.
    pub(crate) fn began(upload: Upload, account: Option<Uuid>) -> Entry {
        Entry {
            account,
            upload: Some(upload),
            ..Default::default()
        }
    }

    /// The version after it.
    pub(crate) fn end(&self) -> Uuid {
        self.versions.last().copied().unwrap_or(self.parent)
    }
}

/// The account of the replica these are about, as of its last sync. One that
/// had nothing yet says nothing: a first upload may never have got there.
pub(crate) fn account(entries: &[Entry]) -> Option<Uuid> {
    let mut syncs = entries.iter().rev().filter(|e| !e.end().is_nil());
    syncs.find_map(|e| e.account)
}

fn grouped<'a>(
    all: impl Iterator<Item = (Uuid, &'a str, i64)>,
) -> BTreeMap<Uuid, BTreeMap<i64, Vec<String>>> {
    let mut times: BTreeMap<Uuid, BTreeMap<i64, Vec<String>>> = BTreeMap::new();
    for (uuid, property, at) in all {
        let of = times.entry(uuid).or_default().entry(at).or_default();
        of.push(property.to_string());
    }
    times
}

/// Entries that go on from each other.
#[derive(Debug, Default)]
struct Line {
    account: Option<Uuid>,
    start: Uuid,
    versions: HashSet<Uuid>,
    times: HashMap<Uuid, HashMap<String, i64>>,
}

impl Line {
    fn of(entries: &[&Entry]) -> Line {
        let mut line = Line {
            account: entries.iter().rev().find_map(|e| e.account),
            start: entries.first().map(|e| e.parent).unwrap_or_default(),
            ..Default::default()
        };
        for e in entries {
            line.versions.extend(e.versions.iter().copied());
            for (uuid, at) in &e.times {
                let of = line.times.entry(*uuid).or_default();
                for (at, properties) in at {
                    of.extend(properties.iter().map(|p| (p.clone(), *at)));
                }
            }
        }
        line
    }

    fn saw(&self, version: Uuid) -> bool {
        version == self.start || self.versions.contains(&version)
    }
}

/// The entries of the lines of `entries`, oldest first, and last those that were
/// read afterwards.
fn lines(entries: &[Entry]) -> (Vec<Vec<&Entry>>, Vec<&Entry>) {
    let mut lines: Vec<Vec<&Entry>> = Vec::new();
    let mut earlier: Vec<&Entry> = Vec::new();
    for e in entries.iter().filter(|e| e.upload.is_none()) {
        if e.earlier {
            if earlier.last().is_some_and(|l| l.end() != e.parent) {
                earlier.clear();
            }
            earlier.push(e);
            continue;
        }
        match lines.last_mut() {
            Some(l) if l.last().is_some_and(|l| l.end() == e.parent) => l.push(e),
            _ => lines.push(vec![e]),
        }
    }
    (lines, earlier)
}

/// All entries, put together.
#[derive(Debug, Default)]
pub(crate) struct Journal {
    now: Line,
    /// The versions it saw before the account's key was replaced: a restored
    /// server may have them again. A line that broke within an account isn't
    /// about that.
    before: HashSet<Uuid>,
    /// Where [`super::Store::read_earlier`] goes on.
    read_to: Uuid,
}

impl Journal {
    /// For a replica whose last version is `base`. If that isn't the last one
    /// here, this may be about another replica, and nothing of it is used.
    pub(crate) fn new(entries: &[Entry], base: Uuid) -> Journal {
        let (mut lines, earlier) = lines(entries);
        let read_to = earlier.last().map(|e| e.end()).unwrap_or_default();
        let ends_here = |l: &Vec<&Entry>| l.last().is_some_and(|e| e.end() == base);
        let mut now = match lines.pop() {
            Some(l) if ends_here(&l) => l,
            _ => {
                let mut now = Line {
                    start: base,
                    ..Default::default()
                };
                if !base.is_nil() && read_to == base {
                    now = Line::of(&earlier);
                }
                return Journal {
                    now,
                    before: HashSet::new(),
                    read_to,
                };
            }
        };
        if !earlier.is_empty() && read_to == now[0].parent {
            now.splice(0..0, earlier);
        }
        let now = Line::of(&now);
        let before = lines.iter().map(|l| Line::of(l));
        let before = before.filter(|l| l.account != now.account);
        let before = before.flat_map(|l| l.versions.into_iter().chain([l.start]));
        let before = before.collect();
        Journal {
            now,
            before,
            read_to,
        }
    }

    pub(crate) fn saw(&self, version: Uuid) -> bool {
        !version.is_nil() && (self.now.saw(version) || self.saw_before(version))
    }

    /// Whether it saw `version` only under a key that was replaced since.
    pub(crate) fn saw_before(&self, version: Uuid) -> bool {
        !self.now.saw(version) && self.before.contains(&version)
    }

    /// Every version up to the last one seen is in here.
    pub(crate) fn is_whole(&self) -> bool {
        self.now.start.is_nil()
    }

    /// The versions that are missing at its start: after the first, up to the
    /// second.
    pub(crate) fn gap(&self) -> Option<(Uuid, Uuid)> {
        (!self.is_whole()).then_some((self.read_to, self.now.start))
    }

    /// When a property was last changed here, as far as the journal knows.
    pub(crate) fn changed(&self, uuid: Uuid, property: &str) -> Option<DateTime<Utc>> {
        let at = self.now.times.get(&uuid)?.get(property)?;
        Some(DateTime::from_timestamp_nanos(*at))
    }

    /// The records it knows that aren't `here` any more, and when they were
    /// deleted. They were removed outright, as Taskwarrior does to purge a task.
    pub(crate) fn gone(&self, here: impl Fn(&Uuid) -> bool) -> HashMap<Uuid, DateTime<Utc>> {
        let all = self.now.times.iter().filter(|(uuid, _)| !here(uuid));
        let all = all.filter_map(|(uuid, of)| Some((*uuid, *of.get(STATUS)?)));
        all.map(|(uuid, at)| (uuid, DateTime::from_timestamp_nanos(at)))
            .collect()
    }

    /// The properties it has a time for, by record.
    pub(crate) fn properties(&self, uuid: Uuid) -> impl Iterator<Item = &str> {
        let of = self.now.times.get(&uuid);
        of.into_iter().flat_map(|of| of.keys().map(String::as_str))
    }
}

/// The same with one entry a line, and without what is never read again.
fn compact(entries: &[Entry]) -> Vec<Entry> {
    let (mut all, earlier) = lines(entries);
    let mut rest = Vec::new();
    if let Some(e) = earlier.last() {
        match all.last_mut().filter(|l| l[0].parent == e.end()) {
            Some(l) => drop(l.splice(0..0, earlier)),
            None => rest = earlier,
        }
    }
    let one = |l: &Vec<&Entry>| {
        let line = Line::of(l);
        let times = line.times.iter().flat_map(|(uuid, of)| {
            of.iter()
                .map(|(p, at)| (*uuid, p.as_str(), *at))
                .collect::<Vec<_>>()
        });
        Entry {
            account: line.account,
            parent: line.start,
            versions: l.iter().flat_map(|e| e.versions.clone()).collect(),
            earlier: false,
            upload: None,
            times: grouped(times),
        }
    };
    let mut out: Vec<Entry> = Vec::new();
    for l in &all {
        let e = one(l);
        out.retain(|o| o.account != e.account);
        out.push(e);
    }
    out.drain(..out.len().saturating_sub(KEEP_ACCOUNTS));
    // Of an earlier key's only the versions are read.
    let last = out.len().saturating_sub(1);
    out[..last].iter_mut().for_each(|e| e.times.clear());
    if !rest.is_empty() {
        let mut e = one(&rest);
        e.earlier = true;
        out.push(e);
    }
    out.extend(entries.iter().filter(|e| e.upload.is_some()).cloned());
    out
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
                    let entries = self.read().await?;
                    let few = compact(&entries);
                    // Not each time, when it is that long all the same.
                    if entries.len() < few.len() + COMPACT_ENTRIES {
                        return Ok(true);
                    }
                    let text: String = few.iter().map(|e| format!("{}\n", json(e))).collect();
                    let tmp = path.with_extension("tmp");
                    std::fs::write(&tmp, text).map_err(|e| io(&tmp, e))?;
                    std::fs::rename(&tmp, path).map_err(|e| io(path, e))?;
                }
                Ok(true)
            }
            #[cfg(target_arch = "wasm32")]
            Slot::Idb(name) => {
                let lines: Vec<String> = new.iter().map(json).collect();
                if idb_journal::add(name, &lines, false).await? > COMPACT_ENTRIES {
                    let few = compact(&self.read().await?);
                    let few: Vec<String> = few.iter().map(json).collect();
                    idb_journal::add(name, &few, true).await?;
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

/// How many syncs are kept apart: in a browser at most, elsewhere above
/// [`COMPACT_AT`].
#[cfg(any(feature = "native", target_arch = "wasm32"))]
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

#[cfg(test)]
mod tests {
    use super::*;

    const T: Uuid = Uuid::from_u128(1000);

    fn v(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    /// A sync from version `parent` to the next that set `property` of [`T`].
    fn entry(parent: u128, property: &str, at: i64) -> Entry {
        let at = DateTime::from_timestamp(at, 0).unwrap();
        let did = std::iter::once(Did::Set(T, property, at));
        Entry::new(Some(v(77)), v(parent), vec![v(parent + 1)], did)
    }

    fn at(j: &Journal, property: &str) -> Option<i64> {
        j.changed(T, property).map(|t| t.timestamp())
    }

    #[test]
    fn the_last_change_counts() {
        let j = Journal::new(
            &[entry(0, "a", 5), entry(1, "b", 7), entry(2, "a", 3)],
            v(3),
        );
        assert_eq!(
            (at(&j, "a"), at(&j, "b"), at(&j, "c")),
            (Some(3), Some(7), None)
        );
        assert!(j.is_whole() && j.gap().is_none());
        // Of a removed record only when it was deleted.
        let now = Utc::now();
        let did = [
            Did::Set(T, "a", now),
            Did::Set(T, STATUS, now),
            Did::Removed(T),
        ];
        let e = Entry::new(None, v(0), vec![v(1)], did.into_iter());
        let j = Journal::new(&[e], v(1));
        assert_eq!((j.changed(T, "a"), j.changed(T, STATUS)), (None, Some(now)));
        assert_eq!(j.gone(|_| false), HashMap::from([(T, now)]));
        assert!(j.gone(|_| true).is_empty());
    }

    /// Nothing from before a sync that wasn't noted is used, nor is a journal
    /// that doesn't end with the replica's version.
    #[test]
    fn a_hole_ends_what_is_trusted() {
        let mut all = vec![entry(0, "a", 1), entry(1, "b", 2), entry(3, "c", 4)];
        let j = Journal::new(&all, v(4));
        assert_eq!((at(&j, "a"), at(&j, "c")), (None, Some(4)));
        assert!(!j.saw(v(1)) && j.saw(v(3)) && !j.is_whole());
        assert_eq!(j.gap(), Some((v(0), v(3))));
        let j = Journal::new(&all, v(9));
        assert_eq!((at(&j, "c"), j.saw(v(4)), j.saw(v(9))), (None, false, true));
        // Read afterwards, in two goes; an unfinished one changes nothing.
        let earlier = |mut e: Entry| {
            e.earlier = true;
            e
        };
        all.push(earlier(entry(0, "a", 1)));
        all.push(earlier(entry(1, "b", 2)));
        assert_eq!(Journal::new(&all, v(4)).gap(), Some((v(2), v(3))));
        all.push(earlier(entry(2, "a", 3)));
        let j = Journal::new(&all, v(4));
        assert!(j.is_whole());
        assert_eq!(
            (at(&j, "a"), at(&j, "b"), at(&j, "c")),
            (Some(3), Some(2), Some(4))
        );
        // On from there, and put together, it says the same.
        all.push(entry(4, "b", 5));
        let few = compact(&all);
        assert_eq!(few.len(), 1);
        let j = Journal::new(&few, v(5));
        assert!(j.is_whole() && (1..=5).all(|n| j.saw(v(n))));
        assert_eq!(
            (at(&j, "a"), at(&j, "b"), at(&j, "c")),
            (Some(3), Some(5), Some(4))
        );
    }

    /// What was known under a key that was replaced since.
    #[test]
    fn an_earlier_key_is_remembered() {
        let new_key = |parent, property, at| Entry {
            account: Some(v(78)),
            versions: vec![v(parent + 101)],
            ..entry(parent, property, at)
        };
        let all = vec![entry(0, STATUS, 8), new_key(0, "b", 9)];
        for all in [compact(&all), all] {
            assert_eq!(all.len(), 2);
            let j = Journal::new(&all, v(101));
            assert!(j.is_whole() && j.saw(v(1)) && j.saw_before(v(1)) && !j.saw_before(v(101)));
            assert_eq!((at(&j, STATUS), at(&j, "b")), (None, Some(9)));
        }
    }

    /// An upload that was begun isn't a sync, and is never forgotten.
    #[test]
    fn a_begun_upload_changes_nothing_else() {
        let upload = Upload {
            id: v(5),
            to: v(78),
        };
        let mut all = vec![entry(0, "a", 5), entry(1, "b", 7)];
        all.insert(1, Entry::began(upload, Some(v(77))));
        all.push(Entry::began(upload, None));
        for all in [compact(&all), all] {
            let j = Journal::new(&all, v(2));
            assert!(j.is_whole() && j.saw(v(1)));
            assert_eq!((at(&j, "a"), at(&j, "b")), (Some(5), Some(7)));
            assert_eq!(account(&all), Some(v(77)));
            let uploads = all.iter().filter(|e| e.upload == Some(upload));
            assert_eq!(uploads.count(), 2);
        }
        // An account that nothing was in yet isn't this device's.
        let none = std::iter::empty();
        let empty = Entry::new(Some(v(9)), v(0), vec![], none);
        assert_eq!(account(&[empty]), None);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_line_cut_short_costs_only_itself() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sync-journal.jsonl");
        let slot = Slot::File(path.clone());
        assert!(slot.read().await.unwrap().is_empty());
        let e = |n| entry(n, "a", n as i64);
        slot.add(&[e(1)]).await.unwrap();
        let mut text = std::fs::read(&path).unwrap();
        text.extend_from_slice(b"\n{\"v\":[\"0000");
        std::fs::write(&path, text).unwrap();
        slot.add(&[e(2)]).await.unwrap();
        assert_eq!(slot.read().await.unwrap(), [e(1), e(2)]);
        // A long one is put together, and loses nothing.
        let long = "x".repeat(8_000);
        let many: Vec<Entry> = (3..700).map(|n| entry(n, &long, n as i64)).collect();
        slot.add(&many).await.unwrap();
        let few = slot.read().await.unwrap();
        assert_eq!(few.len(), 1);
        let j = Journal::new(&few, v(700));
        assert_eq!((at(&j, "a"), at(&j, &long)), (Some(2), Some(699)));
        assert_eq!(j.gap(), Some((v(0), v(1))));
        slot.clear().await.unwrap();
        assert!(slot.read().await.unwrap().is_empty());
        slot.clear().await.unwrap();
    }
}
