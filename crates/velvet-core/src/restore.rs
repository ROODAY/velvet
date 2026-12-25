//! Combining this device with the server of its own account when the server's
//! history isn't the one this device knows: it was restored from a backup, or
//! emptied, or Taskwarrior went on with an emptied one. Nothing is asked and
//! nothing any side holds is dropped.
//!
//! [`fetch`] reads what the server has, [`plan`] compares it with this device,
//! property by property, and the store takes the plan in one transaction. What
//! this device has over the server is then sent by an ordinary sync, with the
//! times it was changed at, so that other devices compare it as usual.
//!
//! Where both sides have a value and they differ:
//! - what this device had already seen from the server is older than what it has
//!   now, so its own value stays;
//! - what this device hasn't changed since the last version it saw gives way;
//! - otherwise the later change wins, by the times of the operations. Where one
//!   isn't known, the record's `modified` is the latest it can be, and the value
//!   that the other side's change replaced is the older one.
//!
//! A property that was removed leaves nothing in the record, so its removal is
//! sent too: another device may still have the value.
//!
//! The server keeps its history, so a record it lacks was lost with a version,
//! unless the history says that it was removed.

use crate::error::{Result, VelvetError};
use crate::keys::{DESCRIPTION, META_UUID, MODIFIED, SCHEMA, SCHEMA_VERSION, STATUS, decode_ts};
use crate::store::journal::{Changed, Journal};
use crate::sync::{FIRST_VERSION, INCOMPLETE, is_gone, map_sync_error};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use taskchampion::server::{
    AddVersionResult, GetVersionResult, HistorySegment, Server, Snapshot, SnapshotUrgency,
    VersionId,
};
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Operation, Replica};
use uuid::Uuid;

pub(crate) type TaskMap = HashMap<String, String>;

/// TaskChampion's `SyncOp`, which is private.
#[derive(Debug, Clone, Deserialize)]
enum Op {
    Create {
        uuid: Uuid,
    },
    Delete {
        uuid: Uuid,
    },
    Update {
        uuid: Uuid,
        property: String,
        value: Option<String>,
        timestamp: DateTime<Utc>,
    },
}

#[derive(Deserialize)]
struct Version {
    operations: Vec<Op>,
}

/// All the server has.
#[derive(Default)]
pub(crate) struct History {
    /// The version it goes on from: nil, unless the start is missing.
    start: Uuid,
    versions: Vec<(Uuid, Vec<Op>)>,
    /// Only where the start is missing: the records as they were after this
    /// many versions.
    snapshot: Option<(usize, HashMap<Uuid, TaskMap>)>,
}

impl History {
    /// Every version there is, oldest first.
    pub(crate) fn versions(&self) -> Vec<Uuid> {
        let start = Some(self.start).filter(|v| !v.is_nil());
        let ids = self.versions.iter().map(|(id, _)| *id);
        start.into_iter().chain(ids).collect()
    }

    pub(crate) fn has(&self, version: Uuid) -> bool {
        version == self.start || self.versions.iter().any(|(id, _)| *id == version)
    }

    /// Whether a new device can't get everything from here.
    pub(crate) fn is_incomplete(&self) -> bool {
        !self.start.is_nil() && self.snapshot.is_none()
    }
}

/// Reads the server's whole history.
pub(crate) async fn fetch(server: &mut dyn Server) -> Result<History> {
    let mut history = History::default();
    let mut next = match server.get_child_version(Uuid::nil()).await {
        Err(e) if is_gone(&e) => server.get_child_version(FIRST_VERSION).await,
        other => other,
    };
    loop {
        let (id, parent, segment) = match next.map_err(map_sync_error)? {
            GetVersionResult::NoSuchVersion => break,
            GetVersionResult::Version {
                version_id,
                parent_version_id,
                history_segment,
            } => (version_id, parent_version_id, history_segment),
        };
        if history.versions.is_empty() {
            history.start = parent;
        }
        let version: Version = serde_json::from_slice(&segment)
            .map_err(|e| VelvetError::Corrupt(format!("a version from the server: {e}")))?;
        history.versions.push((id, version.operations));
        next = server.get_child_version(id).await;
    }
    if !history.start.is_nil()
        && let Some((id, data)) = server.get_snapshot().await.map_err(map_sync_error)?
        && let Some(at) = history.versions.iter().position(|(v, _)| *v == id)
    {
        history.snapshot = Some((at + 1, unpack(id, data).await?));
    }
    Ok(history)
}

/// The records in a snapshot: TaskChampion reads it into an empty replica.
async fn unpack(id: VersionId, data: Snapshot) -> Result<HashMap<Uuid, TaskMap>> {
    struct Only(Option<(VersionId, Snapshot)>);
    type TcResult<T> = std::result::Result<T, taskchampion::Error>;
    #[async_trait::async_trait(?Send)]
    impl Server for Only {
        async fn add_version(
            &mut self,
            _: VersionId,
            _: HistorySegment,
        ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
            Err(taskchampion::Error::ServerUnimplemented)
        }
        async fn get_child_version(&mut self, _: VersionId) -> TcResult<GetVersionResult> {
            Ok(GetVersionResult::NoSuchVersion)
        }
        async fn add_snapshot(&mut self, _: VersionId, _: Snapshot) -> TcResult<()> {
            Err(taskchampion::Error::ServerUnimplemented)
        }
        async fn get_snapshot(&mut self) -> TcResult<Option<(VersionId, Snapshot)>> {
            Ok(self.0.take())
        }
        async fn latest_version_id(&mut self) -> TcResult<VersionId> {
            Err(taskchampion::Error::ServerUnimplemented)
        }
    }
    let mut replica = Replica::new(InMemoryStorage::new());
    let mut server: Box<dyn Server> = Box::new(Only(Some((id, data))));
    let synced = replica.sync(&mut server, true).await;
    synced.map_err(map_sync_error)?;
    let all = replica.all_task_data().await?;
    Ok(all
        .into_iter()
        .map(|(uuid, d)| {
            let map = d.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            (uuid, map)
        })
        .collect())
}

/// This device's side.
pub(crate) struct Device {
    pub records: HashMap<Uuid, TaskMap>,
    pub base: Uuid,
    pub unsynced: Vec<Operation>,
    pub journal: Journal,
}

/// How to combine the two.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Plan {
    /// Changes this device takes from the server.
    pub take: Vec<Operation>,
    /// Changes the server lacks, to be sent, with their times.
    pub give: Vec<Operation>,
    /// How many tasks and lists `give` changes.
    pub put_back: usize,
}

/// When something was changed: at `at`, or no later than that.
#[derive(Debug, Clone, Copy)]
struct When {
    at: DateTime<Utc>,
    exact: bool,
}

/// The time of an operation. A whole second is a record's `modified`, sent for
/// want of the time itself.
fn time_of(timestamp: DateTime<Utc>) -> When {
    When {
        at: timestamp,
        exact: timestamp.timestamp_subsec_nanos() != 0,
    }
}

/// A property on the server.
#[derive(Debug, Clone)]
struct Cell {
    value: Option<String>,
    when: When,
    /// The version that set it: 0 for what was there at the start.
    version: usize,
    /// Its value at the last version this device saw, if it was set since.
    before: Option<Option<String>>,
    /// The values it had before this one.
    past: Vec<Option<String>>,
}

#[derive(Debug, Default)]
struct Rec {
    live: bool,
    created: usize,
    /// The last version that changed it.
    touched: usize,
    removed: Option<usize>,
    cells: HashMap<String, Cell>,
}

fn modified(map: &TaskMap) -> DateTime<Utc> {
    map.get(MODIFIED)
        .and_then(|m| decode_ts(m))
        .unwrap_or_default()
}

/// The server's records. `seen` is the last version this device saw.
fn replay(history: &History, seen: Option<usize>) -> HashMap<Uuid, Rec> {
    let mut recs: HashMap<Uuid, Rec> = HashMap::new();
    let mut from = 0;
    if let Some((upto, records)) = &history.snapshot {
        from = *upto;
        for (uuid, map) in records {
            let bound = When {
                at: modified(map),
                exact: false,
            };
            let cells = map.iter().map(|(k, v)| {
                let cell = Cell {
                    value: Some(v.clone()),
                    when: bound,
                    version: 0,
                    before: None,
                    past: Vec::new(),
                };
                (k.clone(), cell)
            });
            let rec = Rec {
                live: true,
                cells: cells.collect(),
                ..Default::default()
            };
            recs.insert(*uuid, rec);
        }
        // The operations up to it say when the last changes were made.
        for (n, (_, ops)) in history.versions[..from].iter().enumerate() {
            for op in ops {
                match op {
                    Op::Create { uuid } => {
                        if let Some(r) = recs.get_mut(uuid) {
                            r.created = n + 1;
                        }
                    }
                    Op::Delete { uuid } => {
                        let r = recs.entry(*uuid).or_default();
                        r.removed = (!r.live).then_some(n + 1);
                    }
                    Op::Update {
                        uuid,
                        property,
                        timestamp,
                        ..
                    } => {
                        let Some(r) = recs.get_mut(uuid).filter(|r| r.live) else {
                            continue;
                        };
                        r.touched = n + 1;
                        let cell = r.cells.entry(property.clone()).or_insert(Cell {
                            value: None,
                            when: time_of(*timestamp),
                            version: 0,
                            before: None,
                            past: Vec::new(),
                        });
                        cell.version = n + 1;
                        cell.when = time_of(*timestamp);
                    }
                }
            }
        }
    }
    let partial = history.is_incomplete();
    for (n, (_, ops)) in history.versions.iter().enumerate().skip(from) {
        let version = n + 1;
        for op in ops {
            match op {
                Op::Create { uuid } => {
                    let r = recs.entry(*uuid).or_default();
                    if !r.live {
                        *r = Rec {
                            live: true,
                            created: version,
                            touched: version,
                            ..Default::default()
                        };
                    }
                }
                Op::Delete { uuid } => {
                    let r = recs.entry(*uuid).or_default();
                    *r = Rec {
                        removed: Some(version),
                        ..Default::default()
                    };
                }
                Op::Update {
                    uuid,
                    property,
                    value,
                    timestamp,
                } => {
                    if partial && !recs.contains_key(uuid) {
                        // Created before the part that is here.
                        let rec = Rec {
                            live: true,
                            ..Default::default()
                        };
                        recs.insert(*uuid, rec);
                    }
                    let Some(r) = recs.get_mut(uuid).filter(|r| r.live) else {
                        continue;
                    };
                    r.touched = version;
                    let whole = !partial || r.created > 0;
                    let old = r.cells.remove(property);
                    let before = match &old {
                        _ if seen.is_none_or(|k| version <= k) => None,
                        Some(c) if seen.is_some_and(|k| c.version > k) => c.before.clone(),
                        Some(c) => Some(c.value.clone()),
                        None => whole.then_some(None),
                    };
                    let mut past = Vec::new();
                    if let Some(c) = old {
                        past = c.past;
                        past.push(c.value);
                    }
                    let cell = Cell {
                        value: value.clone(),
                        when: time_of(*timestamp),
                        version,
                        before,
                        past,
                    };
                    r.cells.insert(property.clone(), cell);
                }
            }
        }
    }
    recs
}

/// What this device did to a property since its last sync.
struct Unsynced {
    at: DateTime<Utc>,
    /// The value at that sync.
    old: Option<String>,
}

/// This device's unsynced operations, by what they change.
struct Edits {
    edits: HashMap<(Uuid, String), Unsynced>,
    created: HashSet<Uuid>,
    removed: HashSet<Uuid>,
}

impl Edits {
    fn new(ops: &[Operation]) -> Edits {
        let mut e = Edits {
            edits: HashMap::new(),
            created: HashSet::new(),
            removed: HashSet::new(),
        };
        for op in ops {
            match op {
                Operation::Create { uuid } => {
                    e.created.insert(*uuid);
                    e.removed.remove(uuid);
                }
                Operation::Delete { uuid, .. } => {
                    e.removed.insert(*uuid);
                    e.created.remove(uuid);
                }
                Operation::Update {
                    uuid,
                    property,
                    old_value,
                    timestamp,
                    ..
                } => {
                    e.edits
                        .entry((*uuid, property.clone()))
                        .and_modify(|u| u.at = *timestamp)
                        .or_insert_with(|| Unsynced {
                            at: *timestamp,
                            old: old_value.clone(),
                        });
                }
                Operation::UndoPoint => {}
            }
        }
        e
    }
}

/// Works out what each side takes from the other. `None` when this device's
/// last version isn't in `history` though it must be (`own` is false).
/// `HistoryMismatch` when only the end of the history is there, and it goes on
/// from something this device never saw.
pub(crate) fn plan(device: &Device, history: &History, own: bool) -> Result<Option<Plan>> {
    if !own && !history.has(device.base) && !device.base.is_nil() {
        return Ok(None);
    }
    // A journal that doesn't know the last sync may be of another replica.
    let base = device.base;
    let none = Journal::default();
    let journal = match device.journal.saw(base) {
        true => &device.journal,
        false => &none,
    };
    let saw = |v: Uuid| !v.is_nil() && (v == base || journal.saw(v));
    let ids = std::iter::once(history.start).chain(history.versions.iter().map(|(id, _)| *id));
    let ids: Vec<Uuid> = ids.collect();
    let seen = ids.iter().rposition(|v| saw(*v));
    // It went through every version there was, and these aren't among them.
    let seen = seen.or_else(|| {
        let knows = base.is_nil() || journal.is_whole();
        (history.start.is_nil() && knows).then_some(0)
    });
    if history.is_incomplete() && seen.is_none() {
        return Err(VelvetError::HistoryMismatch(INCOMPLETE.into()));
    }
    let server = replay(history, seen);
    let schema = server
        .get(&META_UUID)
        .and_then(|r| r.cells.get(SCHEMA)?.value.as_deref()?.parse::<u32>().ok());
    if schema.is_some_and(|s| s > SCHEMA_VERSION) {
        return Err(VelvetError::UpdateRequired);
    }

    let local = Edits::new(&device.unsynced);
    // The record's `modified` at the last sync.
    let synced_at = |uuid: Uuid, map: &TaskMap| match local.edits.get(&(uuid, MODIFIED.to_string()))
    {
        Some(u) => u.old.as_deref().and_then(decode_ts).unwrap_or_default(),
        None => modified(map),
    };
    let when = |uuid: Uuid, property: &str, map: &TaskMap| -> When {
        if let Some(u) = local.edits.get(&(uuid, property.to_string())) {
            return When {
                at: u.at,
                exact: true,
            };
        }
        match journal.changed(uuid, property) {
            Some(Changed::At(at)) => return When { at, exact: true },
            Some(Changed::By(at)) => return When { at, exact: false },
            None => {}
        }
        // What changed since the last sync is above.
        let at = synced_at(uuid, map);
        When { at, exact: false }
    };

    let mut known: HashMap<Uuid, BTreeSet<&str>> = HashMap::new();
    let edited = local.edits.keys().map(|(u, p)| (*u, p.as_str()));
    for (uuid, property) in journal.properties().chain(edited) {
        known.entry(uuid).or_default().insert(property);
    }
    // What this device knows was removed from a record.
    let removed_from = |uuid: Uuid, map: &TaskMap| -> Vec<&str> {
        let known = known.get(&uuid).into_iter().flatten().copied();
        known.filter(|p| !map.contains_key(*p)).collect()
    };

    let mut plan = Plan::default();
    let mut changed: HashSet<Uuid> = HashSet::new();
    let empty = TaskMap::new();
    let uuids: BTreeSet<Uuid> = device
        .records
        .keys()
        .chain(server.keys())
        .copied()
        .collect();
    for uuid in uuids {
        let here = device.records.get(&uuid);
        let there = server.get(&uuid);
        match (here, there.filter(|r| r.live)) {
            (None, None) => {}
            (Some(map), None) => {
                let removed = there.and_then(|r| r.removed);
                let came_back = local.created.contains(&uuid)
                    || removed.is_some_and(|v| seen.is_some_and(|k| v <= k));
                if removed.is_some() && !came_back {
                    plan.take.push(Operation::Delete {
                        uuid,
                        old_task: map.clone(),
                    });
                    continue;
                }
                plan.give.push(Operation::Create { uuid });
                let mut properties: Vec<_> = map.iter().collect();
                properties.sort();
                for (k, v) in properties {
                    let at = when(uuid, k, map).at;
                    // What a change replaced goes first: a device that still has
                    // that value then finds that it is the older one.
                    if let Some(u) = local.edits.get(&(uuid, k.clone()))
                        && u.old.is_some()
                        && k != MODIFIED
                    {
                        let then = synced_at(uuid, map).min(at);
                        plan.give.push(update(uuid, k, None, u.old.as_ref(), then));
                    }
                    plan.give.push(update(uuid, k, None, Some(v), at));
                }
                for k in removed_from(uuid, map) {
                    let at = when(uuid, k, map).at;
                    plan.give.push(update(uuid, k, None, None, at));
                }
                changed.insert(uuid);
            }
            (None, Some(rec)) => {
                let known = seen.is_some_and(|k| rec.touched <= k && !base.is_nil());
                if local.removed.contains(&uuid) || known {
                    // Removed here, after what the server has.
                    plan.give.push(Operation::Delete {
                        uuid,
                        old_task: empty.clone(),
                    });
                    changed.insert(uuid);
                    continue;
                }
                if history.is_incomplete() && rec.created == 0 {
                    // Only some of its properties are there.
                    continue;
                }
                plan.take.push(Operation::Create { uuid });
                let mut cells: Vec<_> = rec.cells.iter().collect();
                cells.sort_by_key(|(k, _)| *k);
                for (k, cell) in cells {
                    if let Some(v) = &cell.value {
                        plan.take.push(update(uuid, k, None, Some(v), cell.when.at));
                    }
                }
            }
            (Some(map), Some(rec)) => {
                let partial = history.is_incomplete() && rec.created == 0;
                let keys: BTreeSet<&String> = map.keys().chain(rec.cells.keys()).collect();
                let inherited: TaskMap = rec
                    .cells
                    .get(MODIFIED)
                    .and_then(|c| c.value.clone())
                    .map(|m| (MODIFIED.to_string(), m))
                    .into_iter()
                    .collect();
                let absent = Cell {
                    value: None,
                    when: When {
                        at: modified(&inherited),
                        exact: false,
                    },
                    version: rec.created,
                    before: None,
                    past: Vec::new(),
                };
                // (property, here, there, whether this device's stays, both times,
                // whether the time here is exact)
                let mut rows = Vec::new();
                for k in keys {
                    let mine = map.get(k);
                    // Without a start, what isn't there isn't known.
                    if partial && !rec.cells.contains_key(k) {
                        let v = mine.expect("a key of one of the two");
                        let at = when(uuid, k, map).at;
                        plan.give.push(update(uuid, k, None, Some(v), at));
                        continue;
                    }
                    let found = rec.cells.get(k);
                    let cell = found.unwrap_or(&absent);
                    let theirs = cell.value.as_ref();
                    let at = when(uuid, k, map);
                    let never = found.is_none() && history.start.is_nil();
                    let stays = never
                        || mine_stays(MineOrTheirs {
                            property: k,
                            mine,
                            cell,
                            at,
                            unsynced: local.edits.get(&(uuid, k.clone())),
                            seen,
                            later: seen.is_some_and(|n| {
                                local.edits.contains_key(&(uuid, k.clone()))
                                    || journal.changed_after(uuid, k, ids[n])
                            }),
                        });
                    rows.push((k, mine, theirs, stays, at.at, cell.when.at, at.exact));
                }
                // What Velvet blanked long after it was deleted mustn't blank
                // the record if that wasn't deleted after all.
                let status = |stays: bool| match stays {
                    true => map.get(STATUS),
                    false => rec.cells.get(STATUS).and_then(|c| c.value.as_ref()),
                };
                let won = rows.iter().find(|r| r.0 == STATUS).map(|r| r.3);
                if status(won.unwrap_or(true)).map(String::as_str) != Some("deleted") {
                    let blank = |has: &dyn Fn(&str) -> bool, status: Option<&String>| {
                        !has(DESCRIPTION) && status.map(String::as_str) == Some("deleted")
                    };
                    let mine = blank(&|k| map.contains_key(k), status(true));
                    let theirs = blank(
                        &|k| rec.cells.get(k).is_some_and(|c| c.value.is_some()),
                        status(false),
                    );
                    for row in &mut rows {
                        if row.0 != STATUS && row.0 != MODIFIED && mine != theirs {
                            row.3 = theirs;
                        }
                    }
                }
                for k in removed_from(uuid, map) {
                    if !rec.cells.contains_key(k) {
                        let at = when(uuid, k, map).at;
                        plan.give.push(update(uuid, k, None, None, at));
                    }
                }
                for (k, mine, theirs, stays, at, their_at, exact) in rows {
                    if mine == theirs {
                        // The same change, made again later: a third device
                        // may come back with one made in between.
                        if exact && at > their_at && k != MODIFIED {
                            plan.give.push(update(uuid, k, theirs, mine, at));
                        }
                        continue;
                    }
                    if stays {
                        plan.give.push(update(uuid, k, theirs, mine, at));
                        if k != MODIFIED {
                            changed.insert(uuid);
                        }
                    } else {
                        plan.take.push(update(uuid, k, mine, theirs, their_at));
                    }
                }
            }
        }
    }
    changed.remove(&META_UUID);
    plan.put_back = changed.len();
    if history.is_incomplete() && plan.give.is_empty() {
        // Something has to be sent for the server to ask for a snapshot.
        for (k, v) in device.records.get(&META_UUID).into_iter().flatten().take(1) {
            let at = when(META_UUID, k, &device.records[&META_UUID]).at;
            plan.give.push(update(META_UUID, k, Some(v), Some(v), at));
        }
    }
    Ok(Some(plan))
}

fn update(
    uuid: Uuid,
    property: &str,
    old: Option<&String>,
    value: Option<&String>,
    at: DateTime<Utc>,
) -> Operation {
    Operation::Update {
        uuid,
        property: property.to_string(),
        old_value: old.cloned(),
        value: value.cloned(),
        timestamp: at,
    }
}

struct MineOrTheirs<'a> {
    property: &'a str,
    mine: Option<&'a String>,
    cell: &'a Cell,
    at: When,
    unsynced: Option<&'a Unsynced>,
    seen: Option<usize>,
    /// Changed here after that version.
    later: bool,
}

/// Whether this device's value of a property stays (see the module's text).
fn mine_stays(p: MineOrTheirs<'_>) -> bool {
    let theirs = p.cell.value.as_ref();
    if p.property == MODIFIED {
        let secs = |v: Option<&String>| v.and_then(|v| v.parse::<i64>().ok());
        return secs(p.mine) > secs(theirs);
    }
    if p.seen.is_some_and(|k| p.cell.version <= k) {
        return true;
    }
    if !p.later
        && let Some(before) = &p.cell.before
        && before.as_ref() == p.mine
    {
        return false;
    }
    if let Some(u) = p.unsynced
        && !p.cell.when.exact
        && u.old.as_ref() == theirs
    {
        return true;
    }
    if !p.at.exact && p.cell.past.iter().any(|v| v.as_ref() == p.mine) {
        return false;
    }
    p.at.at > p.cell.when.at
}
