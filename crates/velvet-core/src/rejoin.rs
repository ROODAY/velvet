//! Conflict-checked replay ("rejoin"): a device whose history was replaced
//! (key rotation) takes the server's current state and replays its own
//! unsynced edits on top, keeping a conflicting edit only when it is the
//! later one. Spec: accounts design, "Key rotation", "Other devices
//! afterwards".
//!
//! [`collect`] groups the unsynced operations per (task, property); [`plan`]
//! decides, against the server's current records, which of them to apply.
//! Both are pure; [`crate::store::Store::replay`] applies the result.

use crate::keys::{END, ENTRY, META_UUID, MODIFIED, STATUS, decode_ts, encode_ts};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use taskchampion::Operation;
use uuid::Uuid;

/// The [`crate::VelvetError::HistoryMismatch`] message of a rejoin refused
/// because the account holds other tasks: none of the tasks this device
/// synced is in it. Replay is only for the same tasks under a new history
/// (spec: "when both sides share task ids"); anything else would drop this
/// device's synced tasks silently. Callers offer merge, keep-local or
/// keep-server instead.
pub const OTHER_TASKS: &str = "this account holds other tasks than the ones this device synced, so rejoining would drop this device's tasks";

/// The [`crate::VelvetError::InvalidInput`] message of a rejoin refused
/// because the server has no data for the account: rejoining would replace
/// this replica with nothing. Callers point to the upload instead.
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

/// Whether a rejoin must be refused ([`OTHER_TASKS`]): this device has
/// `synced` tasks (live ones it didn't create offline) and none of them is
/// in the freshly pulled replica's `fresh` tasks. A device with no synced
/// task always rejoins.
pub fn other_tasks(synced: &BTreeSet<Uuid>, fresh: impl Fn(&Uuid) -> bool) -> bool {
    !synced.is_empty() && !synced.iter().any(fresh)
}

/// A record's properties, as TaskChampion stores them.
pub type TaskMap = HashMap<String, String>;

/// The device's net edit of one property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The value the device last saw (the first edit's `old_value`).
    pub seen: Option<String>,
    /// The device's final value.
    pub value: Option<String>,
    /// When the device last edited it.
    pub at: DateTime<Utc>,
}

/// The device's unsynced edits, grouped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits {
    /// Per record, per property (`modified` is skipped).
    pub props: BTreeMap<Uuid, BTreeMap<String, Edit>>,
    /// Records the device created.
    pub created: BTreeSet<Uuid>,
    /// Records the device removed outright: join cleanups, and TaskChampion's
    /// expiry of deleted records whose `modified` is over 180 days old (run at
    /// every open). Replayed like plain sync would: removed if still there.
    pub deleted: BTreeSet<Uuid>,
}

/// One change to make to the fresh replica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Create(Uuid),
    Update {
        uuid: Uuid,
        property: String,
        value: Option<String>,
    },
    Delete(Uuid),
}

/// Groups unsynced operations per (record, property).
pub fn collect(ops: &[Operation]) -> Edits {
    let mut e = Edits::default();
    for op in ops {
        match op {
            Operation::Create { uuid } => {
                e.deleted.remove(uuid);
                e.created.insert(*uuid);
            }
            Operation::Delete { uuid, .. } => {
                // What the device did to it before doesn't matter any more.
                e.created.remove(uuid);
                e.props.remove(uuid);
                e.deleted.insert(*uuid);
            }
            Operation::Update {
                uuid,
                property,
                old_value,
                value,
                timestamp,
            } => {
                if property == MODIFIED {
                    continue;
                }
                e.props
                    .entry(*uuid)
                    .or_default()
                    .entry(property.clone())
                    .and_modify(|edit| {
                        edit.value = value.clone();
                        edit.at = *timestamp;
                    })
                    .or_insert_with(|| Edit {
                        seen: old_value.clone(),
                        value: value.clone(),
                        at: *timestamp,
                    });
            }
            Operation::UndoPoint => {}
        }
    }
    e
}

/// What [`plan`] decided.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Records that get at least one of the device's edits.
    pub applied: usize,
    /// Records with at least one edit that isn't applied, so it is lost: the
    /// server's value is newer, or the server no longer has the record. One
    /// record can count here and in `applied`.
    pub left_out: usize,
}

/// Whether leaving this edit out loses something the user did: not a stamp
/// that only goes with another edit, nor a value changed back.
fn is_a_loss(property: &str, edit: &Edit) -> bool {
    property != ENTRY && property != END && edit.seen != edit.value
}

/// The changes that replay `edits` onto `server` (every record the fresh
/// replica holds), and how many tasks and lists get at least one applied
/// edit, a created record counting once. That count is the "N changes from
/// this device" the user is shown, so Velvet's internal meta record
/// isn't counted: the user never sees it as a thing they changed. Removals
/// aren't counted either: they come from join cleanups and expiry, not from
/// the user.
///
/// Per edit, with the server's current value `s`: the task is missing and the
/// device didn't create it, skip; missing and created, create it and apply
/// every edit; `s` is the device's final value, nothing to do; `s` is what the
/// device last saw, apply; otherwise both changed it, and the edit applies
/// only if it is later than the server task's `modified` (unix seconds, so the
/// same second goes to the server; a task without `modified` counts as
/// older). A task that gets any edit also gets `modified`, never moved back.
/// A task the device removed is removed if the server still has it.
pub fn plan(edits: &Edits, server: &HashMap<Uuid, TaskMap>) -> Plan {
    let mut changes = Vec::new();
    let mut applied = 0;
    let mut left_out = 0;
    let uuids: BTreeSet<Uuid> = edits
        .props
        .keys()
        .chain(edits.created.iter())
        .copied()
        .collect();
    let none = BTreeMap::new();
    for uuid in uuids {
        let props = edits.props.get(&uuid).unwrap_or(&none);
        let counts = uuid != META_UUID;
        let (task, server_modified) = match server.get(&uuid) {
            Some(task) => {
                let m = task.get(MODIFIED).and_then(|m| decode_ts(m));
                (Some(task), m.map_or(0, |m| m.timestamp()))
            }
            None if edits.created.contains(&uuid) => {
                changes.push(Change::Create(uuid));
                applied += usize::from(counts);
                (None, 0)
            }
            None => {
                // Deleted on both sides is no loss.
                let deleted = props
                    .get(STATUS)
                    .is_some_and(|e| e.value.as_deref() == Some("deleted"));
                let lost = counts && !deleted && props.iter().any(|(p, e)| is_a_loss(p, e));
                left_out += usize::from(lost);
                continue;
            }
        };
        let mut lost = false;
        let mut latest: Option<i64> = None;
        for (property, edit) in props {
            let apply = match task {
                None => true,
                Some(task) => {
                    let s = task.get(property);
                    if s == edit.value.as_ref() {
                        false
                    } else if s == edit.seen.as_ref() {
                        true
                    } else {
                        let newer = edit.at.timestamp() > server_modified;
                        lost |= !newer && is_a_loss(property, edit);
                        newer
                    }
                }
            };
            if apply {
                changes.push(Change::Update {
                    uuid,
                    property: property.clone(),
                    value: edit.value.clone(),
                });
                latest = latest.max(Some(edit.at.timestamp()));
            }
        }
        left_out += usize::from(lost && counts);
        if let Some(latest) = latest {
            if task.is_some() && counts {
                applied += 1;
            }
            let stamp = DateTime::from_timestamp(latest.max(server_modified), 0)
                .expect("a stored timestamp is in range");
            changes.push(Change::Update {
                uuid,
                property: MODIFIED.to_string(),
                value: Some(encode_ts(stamp)),
            });
        }
    }
    for uuid in &edits.deleted {
        if server.contains_key(uuid) {
            changes.push(Change::Delete(*uuid));
        }
    }
    Plan {
        changes,
        applied,
        left_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// The changes and the added count ([`left_out`] has the third field).
    fn plan(edits: &Edits, server: &HashMap<Uuid, TaskMap>) -> (Vec<Change>, usize) {
        let p = super::plan(edits, server);
        (p.changes, p.applied)
    }

    fn left_out(edits: &Edits, server: &HashMap<Uuid, TaskMap>) -> usize {
        super::plan(edits, server).left_out
    }

    const T: Uuid = Uuid::from_u128(1);
    const U: Uuid = Uuid::from_u128(2);

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(secs, 0).unwrap()
    }

    fn upd(uuid: Uuid, prop: &str, old: Option<&str>, new: Option<&str>, secs: i64) -> Operation {
        Operation::Update {
            uuid,
            property: prop.into(),
            old_value: old.map(String::from),
            value: new.map(String::from),
            timestamp: at(secs),
        }
    }

    fn map(pairs: &[(&str, &str)]) -> TaskMap {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn set(uuid: Uuid, prop: &str, v: &str) -> Change {
        Change::Update {
            uuid,
            property: prop.into(),
            value: Some(v.into()),
        }
    }

    fn modified(uuid: Uuid, secs: i64) -> Change {
        set(uuid, MODIFIED, &secs.to_string())
    }

    /// A device that saw `description = "a"` and changed it to `"b"` at `secs`.
    fn edited_title(secs: i64) -> Edits {
        collect(&[
            Operation::UndoPoint,
            upd(T, "description", Some("a"), Some("b"), secs),
            upd(T, MODIFIED, Some("100"), Some(&secs.to_string()), secs),
        ])
    }

    #[test]
    fn collect_keeps_first_seen_last_value_and_time() {
        let e = collect(&[
            Operation::UndoPoint,
            upd(T, "description", Some("a"), Some("b"), 200),
            upd(T, MODIFIED, Some("100"), Some("200"), 200),
            Operation::UndoPoint,
            upd(T, "description", Some("b"), Some("c"), 300),
            upd(T, "status", Some("pending"), Some("completed"), 300),
        ]);
        assert_eq!(e.props.len(), 1);
        let t = &e.props[&T];
        assert_eq!(t.len(), 2, "modified is skipped: {t:?}");
        assert_eq!(
            t["description"],
            Edit {
                seen: Some("a".into()),
                value: Some("c".into()),
                at: at(300)
            }
        );
        assert_eq!(t["status"].value.as_deref(), Some("completed"));
        assert!(e.created.is_empty() && e.deleted.is_empty());
    }

    #[test]
    fn collect_tracks_creates_and_deletes() {
        let e = collect(&[
            Operation::Create { uuid: T },
            upd(T, "description", None, Some("new"), 200),
            upd(U, "description", Some("x"), Some("y"), 200),
            Operation::Delete {
                uuid: U,
                old_task: map(&[("description", "y")]),
            },
        ]);
        assert_eq!(e.created, BTreeSet::from([T]));
        assert_eq!(e.deleted, BTreeSet::from([U]));
        // A removed record's earlier edits don't matter.
        assert_eq!(e.props.keys().collect::<Vec<_>>(), vec![&T]);
    }

    #[test]
    fn unchanged_on_the_server_applies() {
        let server = HashMap::from([(T, map(&[("description", "a"), (MODIFIED, "100")]))]);
        let (changes, n) = plan(&edited_title(200), &server);
        assert_eq!(changes, vec![set(T, "description", "b"), modified(T, 200)]);
        assert_eq!(n, 1);
    }

    #[test]
    fn already_the_devices_value_does_nothing() {
        let server = HashMap::from([(T, map(&[("description", "b"), (MODIFIED, "300")]))]);
        assert_eq!(plan(&edited_title(200), &server), (vec![], 0));
    }

    #[test]
    fn conflict_goes_to_the_later_edit() {
        let server = |m: &str| HashMap::from([(T, map(&[("description", "z"), (MODIFIED, m)]))]);
        // The device's edit is later: it wins.
        assert_eq!(
            plan(&edited_title(200), &server("150")),
            (vec![set(T, "description", "b"), modified(T, 200)], 1)
        );
        // The server's is later: it stays.
        assert_eq!(plan(&edited_title(200), &server("250")), (vec![], 0));
        // The same second goes to the server.
        assert_eq!(plan(&edited_title(200), &server("200")), (vec![], 0));
    }

    #[test]
    fn modified_never_moves_back() {
        // Applied without a conflict, but the server's task changed later
        // (another property): `modified` keeps the server's time.
        let server = HashMap::from([(
            T,
            map(&[
                ("description", "a"),
                ("status", "deleted"),
                (MODIFIED, "400"),
            ]),
        )]);
        let (changes, n) = plan(&edited_title(200), &server);
        assert_eq!(changes, vec![set(T, "description", "b"), modified(T, 400)]);
        assert_eq!(n, 1);
    }

    #[test]
    fn missing_task_is_skipped_unless_the_device_created_it() {
        assert_eq!(plan(&edited_title(200), &HashMap::new()), (vec![], 0));
        let created = collect(&[
            Operation::UndoPoint,
            Operation::Create { uuid: U },
            upd(U, "description", None, Some("new"), 200),
            upd(U, "status", None, Some("pending"), 201),
        ]);
        assert_eq!(
            plan(&created, &HashMap::new()),
            (
                vec![
                    Change::Create(U),
                    set(U, "description", "new"),
                    set(U, "status", "pending"),
                    modified(U, 201),
                ],
                1
            )
        );
    }

    #[test]
    fn the_count_is_records_changed() {
        // Two properties of one task, one of another, one lost to the server.
        let e = collect(&[
            upd(T, "description", Some("a"), Some("b"), 200),
            upd(T, "status", Some("pending"), Some("completed"), 200),
            upd(U, "description", Some("x"), Some("y"), 200),
            upd(U, "status", Some("pending"), Some("completed"), 200),
        ]);
        let server = HashMap::from([
            (T, map(&[("description", "a"), ("status", "pending")])),
            (
                U,
                map(&[
                    ("description", "x"),
                    ("status", "deleted"),
                    (MODIFIED, "300"),
                ]),
            ),
        ]);
        let (changes, n) = plan(&e, &server);
        assert_eq!(n, 2, "{changes:?}");
        // Nothing applied on a record: it doesn't count.
        let server = HashMap::from([(T, map(&[("description", "b"), ("status", "completed")]))]);
        assert_eq!(plan(&e, &server).1, 0);
        // A created record with no properties still counts once.
        let created = collect(&[Operation::Create { uuid: U }]);
        assert_eq!(
            plan(&created, &HashMap::new()),
            (vec![Change::Create(U)], 1)
        );
        // The meta record's edits apply but aren't counted, created or not.
        let meta = collect(&[upd(META_UUID, "order", Some("a"), Some("b"), 200)]);
        let server = HashMap::from([(META_UUID, map(&[("order", "a")]))]);
        let (changes, n) = plan(&meta, &server);
        assert!(!changes.is_empty());
        assert_eq!(n, 0);
        let meta = collect(&[Operation::Create { uuid: META_UUID }]);
        assert_eq!(plan(&meta, &HashMap::new()).1, 0);
    }

    #[test]
    fn a_created_task_the_server_has_follows_the_rules() {
        // Repeating successors have fixed ids, so another device may have
        // created the same record.
        let created = collect(&[
            Operation::Create { uuid: U },
            upd(U, "description", None, Some("mine"), 200),
            upd(U, "status", None, Some("pending"), 200),
        ]);
        let server = HashMap::from([(
            U,
            map(&[
                ("description", "theirs"),
                ("status", "pending"),
                (MODIFIED, "300"),
            ]),
        )]);
        assert_eq!(plan(&created, &server), (vec![], 0));
    }

    #[test]
    fn delete_removes_a_present_task_only() {
        let e = collect(&[Operation::Delete {
            uuid: T,
            old_task: map(&[("description", "a")]),
        }]);
        let server = HashMap::from([(T, map(&[("description", "a")]))]);
        assert_eq!(plan(&e, &server), (vec![Change::Delete(T)], 0));
        assert_eq!(plan(&e, &HashMap::new()), (vec![], 0));
    }

    #[test]
    fn a_server_task_without_modified_loses_no_edit() {
        // Records written before Velvet stamped `modified` have none: the
        // device's edit counts as later.
        let server = HashMap::from([(T, map(&[("description", "z")]))]);
        assert_eq!(
            plan(&edited_title(200), &server),
            (vec![set(T, "description", "b"), modified(T, 200)], 1)
        );
    }

    #[test]
    fn removing_a_property_is_replayed() {
        let e = collect(&[upd(T, "velvet_deadline", Some("2026-01-01"), None, 200)]);
        let server = HashMap::from([(T, map(&[("velvet_deadline", "2026-01-01")]))]);
        assert_eq!(
            plan(&e, &server),
            (
                vec![
                    Change::Update {
                        uuid: T,
                        property: "velvet_deadline".into(),
                        value: None
                    },
                    modified(T, 200)
                ],
                1
            )
        );
    }

    #[test]
    fn edits_that_lose_to_the_server_are_counted_as_left_out() {
        let e = edited_title(200);
        let server = |m: &str| HashMap::from([(T, map(&[("description", "z"), (MODIFIED, m)]))]);
        // The server's version is newer: the edit is lost.
        assert_eq!(left_out(&e, &server("250")), 1);
        // The device's is newer, or the server already has it: nothing lost.
        assert_eq!(left_out(&e, &server("150")), 0);
        let same = HashMap::from([(T, map(&[("description", "b"), (MODIFIED, "300")]))]);
        assert_eq!(left_out(&e, &same), 0);
        // The server no longer has the task.
        assert_eq!(left_out(&e, &HashMap::new()), 1);
    }

    #[test]
    fn left_out_counts_records_once_and_next_to_added_ones() {
        let e = collect(&[
            upd(T, "description", Some("a"), Some("b"), 200),
            upd(T, "velvet_details", Some("a"), Some("b"), 200),
            upd(T, "due", None, Some("5"), 200),
            upd(U, "description", Some("x"), Some("y"), 200),
        ]);
        let server = HashMap::from([
            (
                T,
                map(&[
                    ("description", "z"),
                    ("velvet_details", "z"),
                    (MODIFIED, "300"),
                ]),
            ),
            (U, map(&[("description", "x"), (MODIFIED, "300")])),
        ]);
        // T's title and details lose, its date is added; U's title is added.
        assert_eq!(left_out(&e, &server), 1);
        assert_eq!(plan(&e, &server).1, 2);
    }

    #[test]
    fn what_nobody_would_miss_is_not_left_out() {
        // Deleted on both sides.
        let deleted = collect(&[
            upd(T, "status", Some("pending"), Some("deleted"), 200),
            upd(T, "end", None, Some("200"), 200),
        ]);
        assert_eq!(left_out(&deleted, &HashMap::new()), 0);
        // Completed on both sides, a moment apart: only the stamps differ.
        let completed = collect(&[
            upd(T, "status", Some("pending"), Some("completed"), 200),
            upd(T, "end", None, Some("200"), 200),
        ]);
        let server = HashMap::from([(
            T,
            map(&[("status", "completed"), ("end", "300"), (MODIFIED, "300")]),
        )]);
        assert_eq!(left_out(&completed, &server), 0);
        // Changed and changed back.
        let back = collect(&[
            upd(T, "description", Some("a"), Some("b"), 200),
            upd(T, "description", Some("b"), Some("a"), 201),
        ]);
        assert_eq!(left_out(&back, &HashMap::new()), 0);
        // Velvet's own settings record.
        let meta = collect(&[upd(META_UUID, "order", Some("a"), Some("b"), 200)]);
        assert_eq!(left_out(&meta, &HashMap::new()), 0);
    }
}
