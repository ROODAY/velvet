//! The schema 2 to schema 3 migration: renames the schema 2 keys, moves
//! date-only dates from noon to local midnight, turns live repeats into
//! Taskwarrior iterative tasks and mirrors subtasks as dependencies.
//!
//! Everything here is pure: [`migrate_record`] and [`plan`] read stored maps
//! and say which keys change. `Store` runs the plan (see `Store::migrate`).
//! A record needs migrating exactly while it holds a legacy key, so the pass
//! is idempotent and a record written later by an older device is picked up
//! by the next pass.

use crate::keys::{
    self, DEADLINE, DEP_PREFIX, DEPENDS, DESCRIPTION, DUE, ITER, ITER_COUNT, ITER_TYPE,
    ITER_TYPE_FIXED_PLUS, KIND, KIND_LIST, KIND_SETTINGS, LIST_DESCRIPTION_PREFIX, LIST_NAME,
    SCHEDULED, SCHEMA, SCHEMA_VERSION, SETTINGS_DESCRIPTION, STATUS, STATUS_ITERATIVE, STATUS_LIST,
    STATUS_META, WAIT, decode_ts, encode_deadline, encode_ts, legacy,
};
use crate::model::RepeatRule;
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use std::collections::{BTreeMap, HashMap};
use uuid::Uuid;

/// Key changes for one record; `None` removes the key.
pub(crate) type Changes = Vec<(String, Option<String>)>;

/// The keys that move to a new name with their value unchanged.
static RENAMES: [(&str, &str); 8] = [
    (legacy::DETAILS, keys::DETAILS),
    (legacy::PARENT, keys::PARENT),
    (legacy::ORDER, keys::ORDER),
    (legacy::STARRED_AT, keys::STARRED_AT),
    (legacy::COMPLETED_WITH, keys::COMPLETED_WITH),
    (legacy::SORT, keys::SORT),
    (legacy::MY_TASKS_NAME, keys::MY_TASKS_NAME),
    (legacy::GOOGLE_ID, keys::GOOGLE_ID),
];

/// Whether the record holds a key only schema 2 wrote.
pub(crate) fn needs_migration(data: &HashMap<String, String>) -> bool {
    legacy::ALL.iter().any(|k| data.contains_key(*k))
}

/// The key changes that bring one record to schema 3, empty when it holds no
/// legacy key. Deterministic (sorted by key) and idempotent: applying the
/// changes leaves nothing for a second call.
///
/// A legacy key was written after any `velvet_*` twin it meets (the
/// migration removes legacy keys, so one that is still there came from an
/// older device), so its value wins.
pub(crate) fn migrate_record(_uuid: Uuid, data: &HashMap<String, String>, tz: Tz) -> Changes {
    if !needs_migration(data) {
        return Vec::new();
    }
    let get = |k: &str| data.get(k).map(String::as_str);
    let mut out: BTreeMap<String, Option<String>> = BTreeMap::new();
    // Writes `value` unless the record holds it already.
    fn put(
        out: &mut BTreeMap<String, Option<String>>,
        data: &HashMap<String, String>,
        key: &str,
        value: String,
    ) {
        if data.get(key) != Some(&value) {
            out.insert(key.to_string(), Some(value));
        }
    }

    // Every legacy key goes; the arms below write what replaces it.
    for key in legacy::ALL {
        if data.contains_key(key) {
            out.insert(key.to_string(), None);
        }
    }
    for (old, new) in RENAMES {
        match data.get(old) {
            Some(v) if !v.is_empty() => put(&mut out, data, new, v.clone()),
            // An older device cleared the value: its twin goes too.
            Some(_) if data.contains_key(new) => {
                out.insert(new.to_string(), None);
            }
            _ => {}
        }
    }

    let status = get(STATUS);
    let has_kind = get(legacy::KIND).is_some() || get(KIND).is_some();
    let is_list =
        get(legacy::KIND) == Some(KIND_LIST) || (!has_kind && status == Some(STATUS_LIST));
    let is_meta =
        get(legacy::KIND) == Some(legacy::KIND_META) || (!has_kind && status == Some(STATUS_META));

    if is_list {
        put(&mut out, data, KIND, KIND_LIST.to_string());
        // Schema 2 kept the name in `description`, so a `description` without
        // the schema 3 prefix is a rename by an older device, newer than any
        // `velvet_name` the record holds.
        let name = get(DESCRIPTION)
            .filter(|d| !d.is_empty() && !d.starts_with(LIST_DESCRIPTION_PREFIX))
            .or(get(LIST_NAME).filter(|n| !n.is_empty()))
            .or(get(DESCRIPTION).and_then(|d| d.strip_prefix(LIST_DESCRIPTION_PREFIX)))
            .unwrap_or("")
            .to_string();
        put(
            &mut out,
            data,
            DESCRIPTION,
            format!("{LIST_DESCRIPTION_PREFIX}{name}"),
        );
        put(&mut out, data, LIST_NAME, name);
    } else if is_meta {
        put(&mut out, data, KIND, KIND_SETTINGS.to_string());
        put(
            &mut out,
            data,
            DESCRIPTION,
            SETTINGS_DESCRIPTION.to_string(),
        );
        put(&mut out, data, SCHEMA, SCHEMA_VERSION.to_string());
    } else {
        migrate_dates(&mut out, data, tz);
        migrate_repeat(&mut out, data, tz);
    }
    out.into_iter().collect()
}

fn day_of(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

fn time(h: u32, m: u32, s: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, s).expect("valid time")
}

/// Date-only `scheduled` moves from noon to local midnight and a deadline's
/// `due` is made 23:59:59. The day key is the truth for the day, so a
/// `scheduled` written at noon in another zone becomes midnight here too.
fn migrate_dates(
    out: &mut BTreeMap<String, Option<String>>,
    data: &HashMap<String, String>,
    tz: Tz,
) {
    if let Some(day) = data.get(legacy::ALLDAY).and_then(|d| day_of(d)) {
        let key = day.format("%Y-%m-%d").to_string();
        if data.get(keys::ALLDAY) != Some(&key) {
            out.insert(keys::ALLDAY.to_string(), Some(key));
        }
        let midnight = keys::local_midnight(day, tz);
        let current = data.get(SCHEDULED).and_then(|s| decode_ts(s));
        let keep = current.is_some_and(|ts| {
            ts == midnight
                || (!keys::day_agrees(ts, day, time(12, 0, 0))
                    && keys::day_agrees(ts, day, time(0, 0, 0)))
        });
        if !keep {
            out.insert(SCHEDULED.to_string(), Some(encode_ts(midnight)));
        }
    }
    if let Some(day) = data.get(legacy::DEADLINE).and_then(|d| day_of(d)) {
        let (due, key) = encode_deadline(day, tz);
        if data.get(DEADLINE) != Some(&key) {
            out.insert(DEADLINE.to_string(), Some(key));
        }
        let current = data.get(DUE).and_then(|s| decode_ts(s));
        if !current.is_some_and(|ts| keys::day_agrees(ts, day, time(23, 59, 59))) {
            out.insert(DUE.to_string(), Some(due));
        }
    }
}

/// An open task that repeats becomes an iterative task. A rule Velvet can't
/// read, or a task with no date to schedule from, stays a one-off: its legacy
/// keys are removed and nothing else is written.
fn migrate_repeat(
    out: &mut BTreeMap<String, Option<String>>,
    data: &HashMap<String, String>,
    tz: Tz,
) {
    let Some(text) = data.get(legacy::REPEAT).filter(|t| !t.is_empty()) else {
        return;
    };
    let live = matches!(
        data.get(STATUS).map(String::as_str),
        Some("pending" | "waiting")
    );
    let Ok(rule) = RepeatRule::from_rrule(text, tz) else {
        return;
    };
    let has_date = |key: &str| match out.get(key) {
        Some(Some(v)) => decode_ts(v).is_some(),
        Some(None) => false,
        None => data.get(key).and_then(|v| decode_ts(v)).is_some(),
    };
    if !live || !(has_date(DUE) || has_date(SCHEDULED) || has_date(WAIT)) {
        return;
    }
    let count = data
        .get(legacy::REPEAT_COUNT)
        .and_then(|c| c.parse::<u32>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or(1);
    for (key, value) in [
        (STATUS, STATUS_ITERATIVE.to_string()),
        (ITER, rule.to_iter(tz)),
        (ITER_TYPE, ITER_TYPE_FIXED_PLUS.to_string()),
        (ITER_COUNT, count.to_string()),
    ] {
        if data.get(key) != Some(&value) {
            out.insert(key.to_string(), Some(value));
        }
    }
}

/// The key changes for a whole replica, per record that has any: each
/// record's [`migrate_record`], plus the dependency mirror a subtask has
/// in Taskwarrior (`dep_<child>` and the parent's `depends`), added for each
/// open or completed child that still names its parent the old way.
pub(crate) fn plan(all: &HashMap<Uuid, HashMap<String, String>>, tz: Tz) -> Vec<(Uuid, Changes)> {
    let mut uuids: Vec<Uuid> = all.keys().copied().collect();
    uuids.sort();
    let mut changes: BTreeMap<Uuid, Changes> = BTreeMap::new();
    let mut children: BTreeMap<Uuid, Vec<Uuid>> = BTreeMap::new();
    for uuid in uuids {
        let data = &all[&uuid];
        let own = migrate_record(uuid, data, tz);
        if !own.is_empty() {
            changes.insert(uuid, own);
        }
        let live = matches!(
            data.get(STATUS).map(String::as_str),
            Some("pending" | "waiting" | "completed")
        );
        if live
            && let Some(parent) = data
                .get(legacy::PARENT)
                .and_then(|p| Uuid::parse_str(p).ok())
            && parent != uuid
            && all.contains_key(&parent)
        {
            children.entry(parent).or_default().push(uuid);
        }
    }
    for (parent, kids) in children {
        let data = &all[&parent];
        let mut ids: Vec<String> = data
            .get(DEPENDS)
            .map(String::as_str)
            .unwrap_or("")
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        let mut extra: Changes = Vec::new();
        let before = ids.len();
        for kid in kids {
            let key = format!("{DEP_PREFIX}{kid}");
            if data.get(&key).map(String::as_str) != Some("x") {
                extra.push((key, Some("x".to_string())));
            }
            let kid = kid.to_string();
            if !ids.contains(&kid) {
                ids.push(kid);
            }
        }
        if ids.len() != before {
            extra.push((DEPENDS.to_string(), Some(ids.join(","))));
        }
        if !extra.is_empty() {
            let entry = changes.entry(parent).or_default();
            entry.extend(extra);
            entry.sort_by(|a, b| a.0.cmp(&b.0));
        }
    }
    changes.into_iter().collect()
}

/// The latest unsynced local write of each record's key: when, and the value
/// it left (`None`: removed).
pub(crate) type LocalWrites = HashMap<(Uuid, String), (DateTime<Utc>, Option<String>)>;

/// One key change with the time to stamp it with.
pub(crate) type StampedChanges = Vec<(String, Option<String>, DateTime<Utc>)>;

/// The schema 2 keys whose value decides `key` when the migration writes it
/// (besides `key` itself).
fn sources(key: &str) -> &'static [&'static str] {
    if let Some((old, _)) = RENAMES.iter().find(|(_, new)| *new == key) {
        return std::slice::from_ref(old);
    }
    match key {
        keys::ALLDAY | SCHEDULED => &[legacy::ALLDAY],
        DEADLINE | DUE => &[legacy::DEADLINE],
        STATUS | ITER | ITER_TYPE | ITER_COUNT => &[legacy::REPEAT, legacy::REPEAT_COUNT],
        KIND => &[legacy::KIND],
        // A list's name: 0.7 renamed a list by writing `description`.
        LIST_NAME => &[DESCRIPTION],
        SCHEMA => &[legacy::SCHEMA],
        _ => &[],
    }
}

/// The keys a schema 2 key's removal clears in schema 3. Removing the repeat rule
/// also ends the iterative status, which [`plan_at_epoch`] handles itself.
fn twins_of_removed(old: &str) -> &'static [&'static str] {
    if let Some((_, new)) = RENAMES.iter().find(|(o, _)| *o == old) {
        return std::slice::from_ref(new);
    }
    match old {
        legacy::ALLDAY => &[keys::ALLDAY],
        legacy::DEADLINE => &[DEADLINE],
        legacy::REPEAT => &[ITER, ITER_TYPE, ITER_COUNT],
        _ => &[],
    }
}

/// [`plan`] for a replica still on schema 2 that may hold unsynced 0.7 edits
/// (the open of such a replica, `Store::migrate(at_epoch = true)`).
///
/// Every change is stamped with the time of the latest unsynced local write
/// to a key that decides it (its schema 2 twin, or the key itself), else with
/// the Unix epoch. So the replica's own 0.7 edits keep their rank against a
/// copy another device migrated at the epoch, and everything else loses to
/// any real edit.
///
/// A 0.7 edit that removed a schema 2 key (unstarring, clearing notes or a
/// date, stopping a repeat) leaves no key to rename. For each one, the
/// schema 3 twins are removed at the same time, so a twin another device
/// migrated before the removal reached it doesn't come back.
pub(crate) fn plan_at_epoch(
    all: &HashMap<Uuid, HashMap<String, String>>,
    tz: Tz,
    local: &LocalWrites,
) -> Vec<(Uuid, StampedChanges)> {
    let epoch = DateTime::<Utc>::UNIX_EPOCH;
    let latest = |uuid: Uuid, key: &str| local.get(&(uuid, key.to_string())).map(|(t, _)| *t);
    let stamp = |uuid: Uuid, key: &str| {
        let mut at = latest(uuid, key);
        for src in sources(key) {
            at = at.max(latest(uuid, src));
        }
        // A subtask's dependency mirror goes with the child's parent edit.
        if let Some(kid) = key
            .strip_prefix(DEP_PREFIX)
            .and_then(|k| Uuid::parse_str(k).ok())
        {
            at = at.max(latest(kid, legacy::PARENT));
        }
        at
    };
    let mut out: BTreeMap<Uuid, StampedChanges> = BTreeMap::new();
    for (uuid, changes) in plan(all, tz) {
        let mut stamped: StampedChanges = Vec::new();
        let mut deps = None;
        for (key, value) in &changes {
            let at = stamp(uuid, key);
            if key.starts_with(DEP_PREFIX) {
                deps = deps.max(at);
            }
            stamped.push((key.clone(), value.clone(), at.unwrap_or(epoch)));
        }
        // `depends` lists every `dep_` key: it is as new as the newest.
        for (key, _, at) in stamped.iter_mut() {
            if key == DEPENDS
                && let Some(d) = deps
            {
                *at = (*at).max(d);
            }
        }
        out.insert(uuid, stamped);
    }

    let mut removed: Vec<(&(Uuid, String), &DateTime<Utc>)> = local
        .iter()
        .filter(|((uuid, key), (_, value))| {
            legacy::ALL.contains(&key.as_str())
                && value.as_deref().is_none_or(str::is_empty)
                && all
                    .get(uuid)
                    .is_some_and(|d| d.get(key).is_none_or(String::is_empty))
        })
        .map(|(k, (at, _))| (k, at))
        .collect();
    removed.sort();
    for ((uuid, key), at) in removed {
        let data = &all[uuid];
        let entry = out.entry(*uuid).or_default();
        let mut clear: Vec<(&str, Option<String>)> = twins_of_removed(key)
            .iter()
            .map(|twin| (*twin, None))
            .collect();
        // A stopped repeat is a plain task again.
        if key == legacy::REPEAT
            && let Some(status @ ("pending" | "waiting")) = data.get(STATUS).map(String::as_str)
        {
            clear.push((STATUS, Some(status.to_string())));
        }
        for (twin, value) in clear {
            if entry.iter().any(|(k, _, _)| k == twin) {
                continue;
            }
            entry.push((twin.to_string(), value, *at));
        }
        entry.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out.into_iter().filter(|(_, c)| !c.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    const NY: Tz = chrono_tz::America::New_York;
    const TOKYO: Tz = chrono_tz::Asia::Tokyo;

    fn u(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn apply(data: &mut HashMap<String, String>, changes: &Changes) {
        for (k, v) in changes {
            match v {
                Some(v) => data.insert(k.clone(), v.clone()),
                None => data.remove(k),
            };
        }
    }

    fn migrated(data: &[(&str, &str)], tz: Tz) -> HashMap<String, String> {
        let mut m = map(data);
        let changes = migrate_record(u(1), &m, tz);
        apply(&mut m, &changes);
        m
    }

    fn assert_no_legacy(m: &HashMap<String, String>) {
        for k in legacy::ALL {
            assert!(!m.contains_key(k), "{k} left in {m:?}");
        }
    }

    fn at_secs(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(secs, 0).unwrap()
    }

    fn writes(w: &[(Uuid, &str, i64, Option<&str>)]) -> LocalWrites {
        w.iter()
            .map(|(u, k, t, v)| ((*u, k.to_string()), (at_secs(*t), v.map(String::from))))
            .collect()
    }

    fn stamped(
        got: &[(Uuid, StampedChanges)],
        uuid: Uuid,
        key: &str,
    ) -> Option<(Option<String>, i64)> {
        got.iter()
            .find(|(u, _)| *u == uuid)?
            .1
            .iter()
            .find(|(k, _, _)| k == key)
            .map(|(_, v, t)| (v.clone(), t.timestamp()))
    }

    #[test]
    fn epoch_plan_stamps_with_the_local_legacy_edit() {
        let all = HashMap::from([(
            u(1),
            map(&[
                ("description", "t"),
                ("status", "pending"),
                (legacy::DETAILS, "mine"),
                (legacy::ORDER, "a0"),
                (legacy::ALLDAY, "2026-01-20"),
                ("scheduled", NOON_NY),
            ]),
        )]);
        let local = writes(&[
            (u(1), legacy::DETAILS, 500, Some("mine")),
            (u(1), legacy::ALLDAY, 700, Some("2026-01-20")),
        ]);
        let got = plan_at_epoch(&all, NY, &local);
        assert_eq!(
            stamped(&got, u(1), keys::DETAILS),
            Some((Some("mine".into()), 500))
        );
        assert_eq!(stamped(&got, u(1), legacy::DETAILS), Some((None, 500)));
        // Untouched here: the epoch.
        assert_eq!(
            stamped(&got, u(1), keys::ORDER),
            Some((Some("a0".into()), 0))
        );
        assert_eq!(stamped(&got, u(1), legacy::ORDER), Some((None, 0)));
        // The day's keys go with the day.
        assert_eq!(stamped(&got, u(1), keys::ALLDAY).unwrap().1, 700);
        assert_eq!(stamped(&got, u(1), SCHEDULED).unwrap().1, 700);
        // With no local writes, it is `plan` at the epoch.
        let none = plan_at_epoch(&all, NY, &LocalWrites::new());
        let plain = plan(&all, NY);
        assert_eq!(none.len(), plain.len());
        for ((u1, c1), (u2, c2)) in none.iter().zip(&plain) {
            assert_eq!(u1, u2);
            let c1: Changes = c1
                .iter()
                .map(|(k, v, t)| {
                    assert_eq!(t.timestamp(), 0);
                    (k.clone(), v.clone())
                })
                .collect();
            assert_eq!(&c1, c2);
        }
    }

    #[test]
    fn epoch_plan_carries_local_removals_to_the_new_keys() {
        // Unstarred, notes cleared and repeat stopped on this 0.7 replica.
        let all = HashMap::from([
            (u(1), map(&[("description", "t"), ("status", "pending")])),
            (u(9), map(&[("status", "prio-meta"), (legacy::SCHEMA, "2")])),
        ]);
        let local = writes(&[
            (u(1), legacy::STARRED_AT, 300, None),
            (u(1), legacy::DETAILS, 400, Some("")),
            (u(1), legacy::REPEAT, 500, None),
            (u(1), legacy::REPEAT_COUNT, 500, None),
            // A removal later undone by a set leaves nothing to clear.
            (u(1), legacy::ORDER, 600, Some("a0")),
        ]);
        let got = plan_at_epoch(&all, NY, &local);
        assert_eq!(stamped(&got, u(1), keys::STARRED_AT), Some((None, 300)));
        assert_eq!(stamped(&got, u(1), keys::DETAILS), Some((None, 400)));
        for k in [ITER, ITER_TYPE, ITER_COUNT] {
            assert_eq!(stamped(&got, u(1), k), Some((None, 500)), "{k}");
        }
        assert_eq!(
            stamped(&got, u(1), STATUS),
            Some((Some("pending".into()), 500))
        );
        assert_eq!(stamped(&got, u(1), keys::ORDER), None);
    }

    #[test]
    fn epoch_plan_stamps_the_dependency_mirror_with_the_childs_parent_edit() {
        let parent = u(1);
        let kid = u(2);
        let all = HashMap::from([
            (parent, map(&[("description", "p"), ("status", "pending")])),
            (
                kid,
                map(&[
                    ("description", "k"),
                    ("status", "pending"),
                    (legacy::PARENT, &parent.to_string()),
                ]),
            ),
        ]);
        let local = writes(&[(kid, legacy::PARENT, 800, Some(&parent.to_string()))]);
        let got = plan_at_epoch(&all, NY, &local);
        assert_eq!(stamped(&got, kid, keys::PARENT).unwrap().1, 800);
        assert_eq!(
            stamped(&got, parent, &format!("{DEP_PREFIX}{kid}"))
                .unwrap()
                .1,
            800
        );
        assert_eq!(stamped(&got, parent, DEPENDS).unwrap().1, 800);
    }

    /// 2026-01-20 12:00 and 00:00 in New York.
    const NOON_NY: &str = "1768928400";
    const MIDNIGHT_NY: &str = "1768885200";

    #[test]
    fn migrates_keys() {
        let parent = u(2).to_string();
        let with = u(3).to_string();
        let m = migrated(
            &[
                ("description", "t"),
                ("status", "completed"),
                (legacy::DETAILS, "notes"),
                (legacy::PARENT, &parent),
                (legacy::ORDER, "a0"),
                (legacy::DEADLINE, "2026-03-05"),
                (legacy::ALLDAY, "2026-01-20"),
                ("scheduled", NOON_NY),
                (legacy::STARRED_AT, "1700000100"),
                (legacy::COMPLETED_WITH, &with),
                (legacy::GOOGLE_ID, "g1"),
                (legacy::REPEAT, "FREQ=DAILY;INTERVAL=1;WKST=MO"),
                (legacy::REPEAT_COUNT, "3"),
                (legacy::PREV, &with),
                (legacy::AUTO_DELETED, "1"),
            ],
            NY,
        );
        assert_no_legacy(&m);
        assert_eq!(m["velvet_details"], "notes");
        assert_eq!(m["velvet_parent"], parent);
        assert_eq!(m["velvet_order"], "a0");
        assert_eq!(m["velvet_deadline"], "2026-03-05");
        assert_eq!(m["velvet_allday"], "2026-01-20");
        assert_eq!(m["velvet_starred_at"], "1700000100");
        assert_eq!(m["velvet_completed_with"], with);
        assert_eq!(m["velvet_google_id"], "g1");
        // History keeps its status and loses its repeat.
        assert_eq!(m["status"], "completed");
        assert!(!m.contains_key("iter") && !m.contains_key("iter_type"));
        // Only Velvet's keys moved.
        assert_eq!(m["description"], "t");
    }

    #[test]
    fn migrates_list_and_meta_records() {
        let list = migrated(
            &[
                ("status", "prio-list"),
                (legacy::KIND, "list"),
                ("description", "Home"),
                (legacy::ORDER, "b"),
                (legacy::SORT, "date"),
            ],
            NY,
        );
        assert_no_legacy(&list);
        assert_eq!(list["velvet_kind"], "list");
        assert_eq!(list["velvet_name"], "Home");
        assert_eq!(list["description"], "Velvet list: Home");
        assert_eq!(list["velvet_order"], "b");
        assert_eq!(list["velvet_sort"], "date");
        assert_eq!(list["status"], "prio-list");

        let meta = migrated(
            &[
                ("status", "prio-meta"),
                (legacy::KIND, legacy::KIND_META),
                (legacy::SCHEMA, "2"),
                (legacy::MY_TASKS_NAME, "Inbox"),
                (legacy::ORDER, "c"),
                (legacy::SORT, "title"),
            ],
            NY,
        );
        assert_no_legacy(&meta);
        assert_eq!(meta["velvet_kind"], "settings");
        assert_eq!(meta["velvet_schema"], "3");
        assert_eq!(meta["velvet_my_tasks_name"], "Inbox");
        assert_eq!(meta["velvet_order"], "c");
        assert_eq!(meta["velvet_sort"], "title");
        assert_eq!(meta["status"], "prio-meta");
    }

    #[test]
    fn a_settings_record_loses_its_schema_2_key_even_when_it_has_schema_3() {
        let meta = migrated(
            &[
                ("status", "prio-meta"),
                ("velvet_kind", "settings"),
                ("velvet_schema", "3"),
                (legacy::KIND, legacy::KIND_META),
                (legacy::SCHEMA, "2"),
            ],
            NY,
        );
        assert_no_legacy(&meta);
        assert_eq!(meta["velvet_schema"], "3");
    }

    #[test]
    fn a_newer_rename_by_an_older_device_beats_the_stale_name() {
        let m = migrated(
            &[
                ("status", "prio-list"),
                (legacy::KIND, "list"),
                // Renamed by a 0.7 device, which writes the bare name.
                ("description", "Renamed"),
                ("velvet_name", "Old name"),
            ],
            NY,
        );
        assert_eq!(m["velvet_name"], "Renamed");
        assert_eq!(m["description"], "Velvet list: Renamed");
        // Already prefixed (a half-migrated record): the name stays.
        let kept = migrated(
            &[
                ("status", "prio-list"),
                (legacy::KIND, "list"),
                ("description", "Velvet list: Kept"),
                ("velvet_name", "Kept"),
            ],
            NY,
        );
        assert_eq!(kept["velvet_name"], "Kept");
    }

    #[test]
    fn a_cleared_legacy_value_clears_its_twin() {
        let m = migrated(
            &[
                ("status", "pending"),
                ("velvet_details", "old notes"),
                (legacy::DETAILS, ""),
                (legacy::GOOGLE_ID, ""),
            ],
            NY,
        );
        assert!(!m.contains_key("velvet_details"));
        assert!(!m.contains_key("velvet_google_id"));
        assert_no_legacy(&m);
    }

    #[test]
    fn moves_allday_noon_to_midnight() {
        let m = migrated(
            &[
                ("description", "t"),
                ("status", "pending"),
                (legacy::ALLDAY, "2026-01-20"),
                ("scheduled", NOON_NY),
            ],
            NY,
        );
        assert_eq!(m["scheduled"], MIDNIGHT_NY);
        assert_eq!(m["velvet_allday"], "2026-01-20");
        assert_no_legacy(&m);
    }

    #[test]
    fn noon_written_in_another_zone_becomes_midnight_here() {
        // Tokyo noon on the 20th is 03:00Z; the day key says the 20th.
        let tokyo_noon = Utc
            .with_ymd_and_hms(2026, 1, 20, 3, 0, 0)
            .unwrap()
            .timestamp()
            .to_string();
        let m = migrated(
            &[
                ("status", "pending"),
                (legacy::ALLDAY, "2026-01-20"),
                ("scheduled", &tokyo_noon),
            ],
            NY,
        );
        assert_eq!(m["scheduled"], MIDNIGHT_NY);
    }

    #[test]
    fn a_missing_or_disagreeing_scheduled_is_set_from_the_day_key() {
        let missing = migrated(&[("status", "pending"), (legacy::ALLDAY, "2026-01-20")], NY);
        assert_eq!(missing["scheduled"], MIDNIGHT_NY);
        let other = Utc
            .with_ymd_and_hms(2026, 6, 1, 9, 30, 0)
            .unwrap()
            .timestamp()
            .to_string();
        let moved = migrated(
            &[
                ("status", "pending"),
                (legacy::ALLDAY, "2026-01-20"),
                ("scheduled", &other),
            ],
            NY,
        );
        assert_eq!(moved["scheduled"], MIDNIGHT_NY);
    }

    #[test]
    fn deadline_due_is_end_of_day_local() {
        // 2026-03-05 23:59:59 in New York (UTC-5).
        let eod = Utc
            .with_ymd_and_hms(2026, 3, 6, 4, 59, 59)
            .unwrap()
            .timestamp()
            .to_string();
        let ok = migrated(
            &[
                ("status", "pending"),
                (legacy::DEADLINE, "2026-03-05"),
                ("due", &eod),
            ],
            NY,
        );
        assert_eq!(ok["due"], eod);
        assert_eq!(ok["velvet_deadline"], "2026-03-05");
        // A `due` that has nothing to do with the day is recomputed from it.
        let off = migrated(
            &[
                ("status", "pending"),
                (legacy::DEADLINE, "2026-03-05"),
                ("due", "1000"),
            ],
            NY,
        );
        assert_eq!(off["due"], eod);
        let none = migrated(
            &[("status", "pending"), (legacy::DEADLINE, "2026-03-05")],
            NY,
        );
        assert_eq!(none["due"], eod);
    }

    #[test]
    fn live_repeat_becomes_iterative() {
        let m = migrated(
            &[
                ("description", "t"),
                ("status", "pending"),
                (legacy::ALLDAY, "2026-01-20"),
                ("scheduled", NOON_NY),
                (
                    legacy::REPEAT,
                    "FREQ=WEEKLY;INTERVAL=1;BYDAY=MO;UNTIL=20270131",
                ),
                (legacy::REPEAT_COUNT, "4"),
                (legacy::PREV, "00000000-0000-0000-0000-000000000009"),
            ],
            NY,
        );
        let rule =
            RepeatRule::from_rrule("FREQ=WEEKLY;INTERVAL=1;BYDAY=MO;UNTIL=20270131", NY).unwrap();
        assert_eq!(m["status"], "iterative");
        assert_eq!(m["iter"], rule.to_iter(NY));
        assert!(
            m["iter"].contains("UNTIL=20270201T045959Z"),
            "{}",
            m["iter"]
        );
        assert_eq!(m["iter_type"], "fixed+");
        assert_eq!(m["iter_count"], "4");
        assert_no_legacy(&m);
    }

    #[test]
    fn repeat_without_a_count_starts_at_one() {
        let m = migrated(
            &[
                ("status", "pending"),
                ("scheduled", NOON_NY),
                (legacy::ALLDAY, "2026-01-20"),
                (legacy::REPEAT, "FREQ=DAILY;INTERVAL=1;WKST=MO"),
            ],
            NY,
        );
        assert_eq!(m["iter_count"], "1");
    }

    #[test]
    fn an_unreadable_or_dateless_repeat_stays_a_one_off() {
        let bad = migrated(
            &[
                ("status", "pending"),
                ("scheduled", NOON_NY),
                (legacy::ALLDAY, "2026-01-20"),
                (legacy::REPEAT, "FREQ=SECONDLY"),
                (legacy::REPEAT_COUNT, "2"),
            ],
            NY,
        );
        assert_eq!(bad["status"], "pending");
        assert!(!bad.contains_key("iter") && !bad.contains_key("iter_count"));
        assert_no_legacy(&bad);
        let dateless = migrated(
            &[
                ("status", "pending"),
                (legacy::REPEAT, "FREQ=DAILY;INTERVAL=1"),
            ],
            NY,
        );
        assert_eq!(dateless["status"], "pending");
        assert!(!dateless.contains_key("iter"));
        assert_no_legacy(&dateless);
    }

    #[test]
    fn history_loses_repeat_keys() {
        for status in ["completed", "deleted"] {
            let m = migrated(
                &[
                    ("status", status),
                    ("scheduled", "1768928400"),
                    (legacy::REPEAT, "FREQ=DAILY;INTERVAL=1;WKST=MO"),
                    (legacy::REPEAT_COUNT, "2"),
                    (legacy::PREV, "00000000-0000-0000-0000-000000000009"),
                    (legacy::AUTO_DELETED, "1"),
                ],
                NY,
            );
            assert_eq!(m["status"], status);
            assert_eq!(m["scheduled"], "1768928400");
            assert!(!m.contains_key("iter"));
            assert_no_legacy(&m);
        }
    }

    #[test]
    fn subtask_gets_mirror() {
        let (p, c) = (u(10), u(11));
        let all = HashMap::from([
            (p, map(&[("description", "p"), ("status", "pending")])),
            (
                c,
                map(&[
                    ("description", "c"),
                    ("status", "pending"),
                    (legacy::PARENT, &p.to_string()),
                ]),
            ),
        ]);
        let plan = plan(&all, NY);
        let parent: HashMap<_, _> = plan
            .iter()
            .find(|(u, _)| *u == p)
            .unwrap()
            .1
            .iter()
            .cloned()
            .collect();
        assert_eq!(parent[&format!("dep_{c}")], Some("x".to_string()));
        assert_eq!(parent["depends"], Some(c.to_string()));
        let child: HashMap<_, _> = plan
            .iter()
            .find(|(u, _)| *u == c)
            .unwrap()
            .1
            .iter()
            .cloned()
            .collect();
        assert_eq!(child["velvet_parent"], Some(p.to_string()));
    }

    #[test]
    fn mirrors_append_to_existing_depends_and_skip_deleted_children() {
        let (p, c1, c2, gone) = (u(10), u(11), u(12), u(13));
        let existing = u(99).to_string();
        let kid = |status: &str| map(&[("status", status), (legacy::PARENT, &p.to_string())]);
        let all = HashMap::from([
            (
                p,
                map(&[
                    ("status", "pending"),
                    ("depends", &existing),
                    (&format!("dep_{existing}"), "x"),
                ]),
            ),
            (c1, kid("pending")),
            (c2, kid("completed")),
            (gone, kid("deleted")),
        ]);
        let plan = plan(&all, NY);
        let parent: HashMap<_, _> = plan
            .iter()
            .find(|(u, _)| *u == p)
            .unwrap()
            .1
            .iter()
            .cloned()
            .collect();
        assert_eq!(parent["depends"], Some(format!("{existing},{c1},{c2}")),);
        assert!(!parent.contains_key(&format!("dep_{gone}")));
    }

    #[test]
    fn migration_idempotent() {
        let (p, c, l) = (u(10), u(11), u(12));
        let mut all = HashMap::from([
            (
                p,
                map(&[
                    ("status", "pending"),
                    ("scheduled", NOON_NY),
                    (legacy::ALLDAY, "2026-01-20"),
                    (legacy::DEADLINE, "2026-03-05"),
                    (legacy::REPEAT, "FREQ=DAILY;INTERVAL=1;WKST=MO"),
                ]),
            ),
            (
                c,
                map(&[("status", "pending"), (legacy::PARENT, &p.to_string())]),
            ),
            (
                l,
                map(&[
                    ("status", "prio-list"),
                    (legacy::KIND, "list"),
                    ("description", "Home"),
                ]),
            ),
            (
                META_UUID_FOR_TEST,
                map(&[
                    ("status", "prio-meta"),
                    (legacy::KIND, legacy::KIND_META),
                    (legacy::SCHEMA, "2"),
                ]),
            ),
        ]);
        for (uuid, changes) in plan(&all, NY) {
            apply(all.get_mut(&uuid).unwrap(), &changes);
        }
        assert_eq!(all[&p]["scheduled"], MIDNIGHT_NY);
        for (uuid, data) in &all {
            assert!(migrate_record(*uuid, data, NY).is_empty(), "{uuid}");
            // The other zone leaves migrated data alone too.
            assert!(migrate_record(*uuid, data, TOKYO).is_empty(), "{uuid}");
        }
        assert!(plan(&all, NY).is_empty());
    }

    const META_UUID_FOR_TEST: Uuid = keys::META_UUID;

    #[test]
    fn two_devices_converge() {
        // The same schema 2 task, migrated on a New York and a Tokyo device.
        let original = map(&[
            ("description", "t"),
            ("status", "pending"),
            (legacy::ALLDAY, "2026-01-20"),
            ("scheduled", NOON_NY),
        ]);
        for last in [NY, TOKYO] {
            let mut merged = original.clone();
            // Each device's changes are applied in turn, as a merge of both op sets would.
            for tz in [NY, TOKYO, last] {
                let changes = migrate_record(u(1), &original, tz);
                apply(&mut merged, &changes);
            }
            assert_no_legacy(&merged);
            assert_eq!(merged["velvet_allday"], "2026-01-20");
            let when = keys::decode_when(
                merged.get("scheduled").map(String::as_str),
                merged.get("velvet_allday").map(String::as_str),
                NY,
            );
            assert_eq!(
                when,
                Some(crate::model::When::AllDay(
                    NaiveDate::from_ymd_opt(2026, 1, 20).unwrap()
                ))
            );
            let in_tokyo = keys::decode_when(
                merged.get("scheduled").map(String::as_str),
                merged.get("velvet_allday").map(String::as_str),
                TOKYO,
            );
            assert_eq!(in_tokyo, when);
        }
    }

    #[test]
    fn a_record_with_no_legacy_key_is_untouched() {
        let m = map(&[
            ("status", "pending"),
            ("velvet_allday", "2026-01-20"),
            ("scheduled", NOON_NY),
        ]);
        assert!(migrate_record(u(1), &m, NY).is_empty());
    }

    // ---- the rehearsal ----

    /// What the owner's data holds, one shape per row. `legacy_map` writes
    /// each as 0.7 did; `new_map` writes the result the migration must reach.
    #[derive(Clone, Default)]
    struct Fx {
        id: u128,
        title: &'static str,
        status: &'static str,
        list: Option<&'static str>,
        parent: Option<u128>,
        order: Option<&'static str>,
        details: &'static str,
        day: Option<(i32, u32, u32)>,
        at: Option<i64>,
        deadline: Option<(i32, u32, u32)>,
        star: Option<i64>,
        repeat: Option<&'static str>,
        count: u32,
        google: Option<&'static str>,
        done_with: Option<u128>,
        end: Option<i64>,
        prev: Option<u128>,
        auto_deleted: bool,
        /// Keys Velvet doesn't own (UDAs, annotations, tags, `wait`): never touched.
        extra: &'static [(&'static str, &'static str)],
    }

    fn at(tz: Tz, (y, m, d): (i32, u32, u32), h: u32, mi: u32, s: u32) -> String {
        tz.with_ymd_and_hms(y, m, d, h, mi, s)
            .unwrap()
            .timestamp()
            .to_string()
    }

    fn id_str(n: u128) -> String {
        u(n).to_string()
    }

    /// The task as schema 2 stored it, written on a New York device.
    fn legacy_map(f: &Fx) -> HashMap<String, String> {
        let mut m = map(&[
            ("description", f.title),
            ("status", f.status),
            ("entry", "1700000000"),
            ("modified", "1700000500"),
        ]);
        let mut put = |k: &str, v: String| {
            m.insert(k.to_string(), v);
        };
        if let Some(l) = f.list {
            put("project", l.to_string());
        }
        if !f.details.is_empty() {
            put(legacy::DETAILS, f.details.to_string());
        }
        if let Some(p) = f.parent {
            put(legacy::PARENT, id_str(p));
        }
        if let Some(o) = f.order {
            put(legacy::ORDER, o.to_string());
        }
        if let Some(d) = f.day {
            put("scheduled", at(NY, d, 12, 0, 0));
            put(legacy::ALLDAY, format!("{:04}-{:02}-{:02}", d.0, d.1, d.2));
        }
        if let Some(t) = f.at {
            put("scheduled", t.to_string());
        }
        if let Some(d) = f.deadline {
            put("due", at(NY, d, 23, 59, 59));
            put(
                legacy::DEADLINE,
                format!("{:04}-{:02}-{:02}", d.0, d.1, d.2),
            );
        }
        if let Some(t) = f.star {
            put("tag_starred", String::new());
            put(legacy::STARRED_AT, t.to_string());
        }
        if let Some(r) = f.repeat {
            put(legacy::REPEAT, r.to_string());
            if f.count != 1 {
                put(legacy::REPEAT_COUNT, f.count.to_string());
            }
        }
        if let Some(t) = f.end {
            put("end", t.to_string());
        }
        if let Some(w) = f.done_with {
            put(legacy::COMPLETED_WITH, id_str(w));
        }
        if let Some(p) = f.prev {
            put(legacy::PREV, id_str(p));
        }
        if f.auto_deleted {
            put(legacy::AUTO_DELETED, "1".to_string());
        }
        if let Some(g) = f.google {
            put(legacy::GOOGLE_ID, g.to_string());
        }
        for (k, v) in f.extra {
            put(k, v.to_string());
        }
        m
    }

    /// The task as schema 3 stores it, once migrated on a device in `tz`.
    fn new_map(f: &Fx, tz: Tz) -> HashMap<String, String> {
        let mut m = map(&[
            ("description", f.title),
            ("status", f.status),
            ("entry", "1700000000"),
            ("modified", "1700000500"),
        ]);
        let mut put = |k: &str, v: String| {
            m.insert(k.to_string(), v);
        };
        if let Some(l) = f.list {
            put("project", l.to_string());
        }
        if !f.details.is_empty() {
            put("velvet_details", f.details.to_string());
        }
        if let Some(p) = f.parent {
            put("velvet_parent", id_str(p));
        }
        if let Some(o) = f.order {
            put("velvet_order", o.to_string());
        }
        if let Some(d) = f.day {
            put("scheduled", at(tz, d, 0, 0, 0));
            put("velvet_allday", format!("{:04}-{:02}-{:02}", d.0, d.1, d.2));
        }
        if let Some(t) = f.at {
            put("scheduled", t.to_string());
        }
        if let Some(d) = f.deadline {
            // The deadline's `due` already was 23:59:59 where it was written.
            put("due", at(NY, d, 23, 59, 59));
            put(
                "velvet_deadline",
                format!("{:04}-{:02}-{:02}", d.0, d.1, d.2),
            );
        }
        if let Some(t) = f.star {
            put("tag_starred", String::new());
            put("velvet_starred_at", t.to_string());
        }
        if let Some(r) = f.repeat
            && matches!(f.status, "pending" | "waiting")
        {
            put("status", "iterative".to_string());
            put("iter", RepeatRule::from_rrule(r, tz).unwrap().to_iter(tz));
            put("iter_type", "fixed+".to_string());
            put("iter_count", f.count.to_string());
        }
        if let Some(t) = f.end {
            put("end", t.to_string());
        }
        if let Some(w) = f.done_with {
            put("velvet_completed_with", id_str(w));
        }
        if let Some(g) = f.google {
            put("velvet_google_id", g.to_string());
        }
        for (k, v) in f.extra {
            put(k, v.to_string());
        }
        m
    }

    fn fixture() -> Vec<Fx> {
        let t = |id: u128, title: &'static str| Fx {
            id,
            title,
            status: "pending",
            count: 1,
            ..Fx::default()
        };
        let in_home = |f: Fx| Fx {
            list: Some("Home"),
            ..f
        };
        let day = Some((2026, 1, 20));
        let mut rows = vec![
            // My Tasks: plain, starred, timed, date-only, deadline, both, imported.
            t(1, "plain"),
            Fx {
                star: Some(1_700_000_100),
                order: Some("a1"),
                ..t(2, "starred")
            },
            Fx {
                at: Some(1_770_150_600),
                ..t(3, "timed")
            },
            Fx {
                day,
                ..t(4, "date only")
            },
            Fx {
                deadline: Some((2026, 3, 5)),
                ..t(5, "deadline")
            },
            Fx {
                day: Some((2026, 2, 3)),
                deadline: Some((2026, 2, 10)),
                ..t(6, "date and deadline")
            },
            Fx {
                google: Some("g-123"),
                details: "from Google\nline 2",
                day: Some((2026, 12, 31)),
                ..t(7, "imported")
            },
            // Subtasks, with order, one starred, a deleted one, a completed family.
            in_home(Fx {
                order: Some("m"),
                ..t(20, "parent")
            }),
            in_home(Fx {
                parent: Some(20),
                order: Some("a"),
                ..t(21, "child a")
            }),
            in_home(Fx {
                parent: Some(20),
                order: Some("b"),
                star: Some(1_700_000_200),
                day,
                ..t(22, "child b")
            }),
            in_home(Fx {
                parent: Some(20),
                status: "deleted",
                end: Some(1_700_000_300),
                ..t(25, "deleted child")
            }),
            in_home(Fx {
                status: "completed",
                end: Some(1_700_000_400),
                order: Some("n"),
                ..t(23, "done parent")
            }),
            in_home(Fx {
                parent: Some(23),
                status: "completed",
                end: Some(1_700_000_400),
                done_with: Some(23),
                ..t(24, "done child")
            }),
        ];
        // Each repeat the dialog makes, on a date-only task.
        let repeats: [(u128, &'static str, &'static str, u32); 9] = [
            (30, "daily", "FREQ=DAILY;INTERVAL=1;WKST=MO", 1),
            (
                31,
                "weekly mo we",
                "FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE;WKST=MO",
                3,
            ),
            (
                32,
                "monthly 31st",
                "FREQ=MONTHLY;INTERVAL=1;BYMONTHDAY=31;WKST=MO",
                1,
            ),
            (
                33,
                "monthly 2nd tuesday",
                "FREQ=MONTHLY;INTERVAL=1;BYDAY=2TU;WKST=MO",
                1,
            ),
            (34, "yearly", "FREQ=YEARLY;INTERVAL=1;WKST=MO", 1),
            (
                35,
                "until",
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=FR;UNTIL=20270131;WKST=MO",
                2,
            ),
            (36, "after 10", "FREQ=DAILY;INTERVAL=3;COUNT=10;WKST=MO", 4),
            (
                37,
                "last friday",
                "FREQ=MONTHLY;INTERVAL=1;BYDAY=-1FR;WKST=MO",
                1,
            ),
            (
                38,
                "until a month end",
                "FREQ=MONTHLY;INTERVAL=1;BYMONTHDAY=28;UNTIL=20261231;WKST=MO",
                1,
            ),
        ];
        for (id, title, rule, count) in repeats {
            rows.push(Fx {
                day,
                repeat: Some(rule),
                count,
                ..t(id, title)
            });
        }
        rows.push(Fx {
            at: Some(1_770_150_600),
            repeat: Some("FREQ=DAILY;INTERVAL=1;WKST=MO"),
            ..t(39, "timed repeat")
        });
        // Waiting tasks, and keys that belong to Taskwarrior and its users.
        rows.push(Fx {
            status: "waiting",
            day,
            extra: &[("wait", "1893456000")],
            ..t(45, "waiting")
        });
        rows.push(Fx {
            status: "waiting",
            day,
            repeat: Some("FREQ=WEEKLY;INTERVAL=1;BYDAY=TH;WKST=MO"),
            extra: &[("wait", "1893456000")],
            ..t(46, "waiting repeat")
        });
        rows.push(Fx {
            star: Some(1_700_000_100),
            deadline: Some((2026, 4, 1)),
            extra: &[
                ("priority", "H"),
                ("estimate", "PT2H"),
                ("annotation_1700000000", "called them"),
                ("annotation_1700000900", "sent the form"),
                ("tag_home", ""),
                ("project_x_uda", "yes"),
            ],
            ..t(47, "taskwarrior keys")
        });
        // A completed instance, its open successor, and a deleted successor.
        rows.push(Fx {
            status: "completed",
            day: Some((2026, 1, 13)),
            end: Some(1_768_900_000),
            repeat: Some("FREQ=WEEKLY;INTERVAL=1;BYDAY=TU;WKST=MO"),
            ..t(40, "weekly report")
        });
        rows.push(Fx {
            day: Some((2026, 1, 20)),
            repeat: Some("FREQ=WEEKLY;INTERVAL=1;BYDAY=TU;WKST=MO"),
            count: 2,
            prev: Some(40),
            ..t(41, "weekly report")
        });
        rows.push(Fx {
            status: "completed",
            day: Some((2026, 1, 5)),
            end: Some(1_767_700_000),
            repeat: Some("FREQ=DAILY;INTERVAL=1;WKST=MO"),
            ..t(43, "daily check")
        });
        rows.push(Fx {
            status: "deleted",
            day: Some((2026, 1, 6)),
            end: Some(1_767_800_000),
            repeat: Some("FREQ=DAILY;INTERVAL=1;WKST=MO"),
            prev: Some(43),
            auto_deleted: true,
            ..t(44, "daily check")
        });
        rows
    }

    /// Lists (including an empty one and a deleted one) and the settings.
    fn lists_legacy() -> Vec<(Uuid, HashMap<String, String>)> {
        let list = |n: u128, name: &str, order: &str, sort: &str, status: &str| {
            (
                u(n),
                map(&[
                    ("status", status),
                    (legacy::KIND, "list"),
                    ("description", name),
                    (legacy::ORDER, order),
                    (legacy::SORT, sort),
                    ("modified", "1700000500"),
                ]),
            )
        };
        vec![
            list(10, "Home", "a", "date", "prio-list"),
            list(11, "Work", "b", "deadline", "prio-list"),
            list(12, "Empty", "c", "my_order", "prio-list"),
            list(13, "Old", "d", "title", "deleted"),
            (
                keys::META_UUID,
                map(&[
                    ("status", "prio-meta"),
                    (legacy::KIND, "meta"),
                    (legacy::SCHEMA, "2"),
                    (legacy::MY_TASKS_NAME, "Inbox"),
                    (legacy::ORDER, "m"),
                    (legacy::SORT, "starred_recently"),
                    ("modified", "1700000500"),
                ]),
            ),
        ]
    }

    fn lists_new() -> Vec<(Uuid, HashMap<String, String>)> {
        let list = |n: u128, name: &str, order: &str, sort: &str, status: &str| {
            (
                u(n),
                map(&[
                    ("status", status),
                    ("velvet_kind", "list"),
                    ("description", &format!("Velvet list: {name}")),
                    ("velvet_name", name),
                    ("velvet_order", order),
                    ("velvet_sort", sort),
                    ("modified", "1700000500"),
                ]),
            )
        };
        vec![
            list(10, "Home", "a", "date", "prio-list"),
            list(11, "Work", "b", "deadline", "prio-list"),
            list(12, "Empty", "c", "my_order", "prio-list"),
            list(13, "Old", "d", "title", "deleted"),
            (
                keys::META_UUID,
                map(&[
                    ("status", "prio-meta"),
                    ("velvet_kind", "settings"),
                    ("description", "Velvet settings"),
                    ("velvet_schema", "3"),
                    ("velvet_my_tasks_name", "Inbox"),
                    ("velvet_order", "m"),
                    ("velvet_sort", "starred_recently"),
                    ("modified", "1700000500"),
                ]),
            ),
        ]
    }

    /// Records of the fixture, with the subtask mirror added to the new shape.
    fn records(new_for: Option<Tz>) -> Vec<(Uuid, HashMap<String, String>)> {
        let rows = fixture();
        let mut out: Vec<(Uuid, HashMap<String, String>)> = match new_for {
            None => lists_legacy(),
            Some(_) => lists_new(),
        };
        for f in &rows {
            let m = match new_for {
                None => legacy_map(f),
                Some(tz) => new_map(f, tz),
            };
            out.push((u(f.id), m));
        }
        if new_for.is_some() {
            // Taskwarrior's `depends` on the parent of each open or completed subtask.
            for parent in rows
                .iter()
                .filter_map(|f| f.parent)
                .collect::<std::collections::BTreeSet<_>>()
            {
                let kids: Vec<u128> = rows
                    .iter()
                    .filter(|f| f.parent == Some(parent) && f.status != "deleted")
                    .map(|f| f.id)
                    .collect();
                let rec = &mut out.iter_mut().find(|(id, _)| *id == u(parent)).unwrap().1;
                for k in &kids {
                    rec.insert(format!("dep_{}", u(*k)), "x".to_string());
                }
                rec.insert(
                    "depends".to_string(),
                    kids.iter()
                        .map(|k| id_str(*k))
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
        }
        out
    }

    /// Opens a sqlite store over `records`, the way a device holds them, and
    /// then opens it again with `Store::open`, which migrates.
    #[cfg(feature = "native")]
    async fn open_over(
        records: Vec<(Uuid, HashMap<String, String>)>,
        tz: Tz,
    ) -> (
        tempfile::TempDir,
        crate::store::Store<taskchampion::SqliteStorage>,
    ) {
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut bare = crate::store::Store::open_bare(open().await.unwrap(), tz)
            .await
            .unwrap();
        bare.import_as_new(records).await.unwrap();
        drop(bare);
        let store = crate::store::Store::open(open().await.unwrap(), tz)
            .await
            .unwrap();
        (tmp, store)
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn synthetic_rehearsal() {
        use crate::model::{ListKey, TaskId};
        use crate::views;
        let rows = fixture();
        // Nearly every record is old data (a plain task has no schema 2 key).
        let old = records(None);
        let stale = old.iter().filter(|(_, m)| needs_migration(m)).count();
        assert!(stale > 25 && stale < old.len(), "{stale} of {}", old.len());
        assert!(
            rows.iter()
                .any(|f| f.repeat.is_some() && f.status == "pending")
        );

        for tz in [NY, TOKYO] {
            let (_a, mut migrated) = open_over(records(None), tz).await;
            // The same data written as schema 3 to begin with (the oracle).
            let (_b, mut expected) = open_over(records(Some(tz)), tz).await;

            // Record for record, key for key.
            let mut got = migrated.export_all().await.unwrap();
            let mut want = expected.export_all().await.unwrap();
            got.sort_by_key(|(id, _)| *id);
            want.sort_by_key(|(id, _)| *id);
            for ((gid, g), (wid, w)) in got.iter().zip(want.iter()) {
                assert_eq!(gid, wid);
                assert_eq!(g, w, "record {gid} in {tz}");
            }
            assert_eq!(got.len(), want.len());
            for (_, m) in &got {
                assert_no_legacy(m);
            }

            // Every view, field for field, on two different days.
            for (today, now) in [
                (crate::test_support::today(), crate::test_support::now()),
                (
                    NaiveDate::from_ymd_opt(2026, 1, 20).unwrap(),
                    Utc.with_ymd_and_hms(2026, 1, 20, 15, 0, 0).unwrap(),
                ),
            ] {
                let (mi, ei) = (migrated.index(), expected.index());
                assert_eq!(mi, ei);
                let lists = views::lists(mi, today, now);
                assert_eq!(lists, views::lists(ei, today, now));
                let names: Vec<_> = lists.iter().map(|l| l.name.as_str()).collect();
                assert_eq!(
                    names,
                    ["Home", "Work", "Empty", "Inbox"],
                    "the deleted list is gone"
                );
                let mut keys: Vec<ListKey> = lists.iter().map(|l| l.key.clone()).collect();
                keys.push(ListKey::MyTasks);
                for key in &keys {
                    let a = views::list_view(mi, key, today, now).unwrap();
                    assert_eq!(a, views::list_view(ei, key, today, now).unwrap(), "{key:?}");
                }
                assert_eq!(
                    views::starred_view(mi, today, now),
                    views::starred_view(ei, today, now)
                );
                for f in &rows {
                    assert_eq!(
                        views::task(
                            mi,
                            TaskId(u(f.id)),
                            crate::test_support::today(),
                            crate::test_support::now()
                        ),
                        views::task(
                            ei,
                            TaskId(u(f.id)),
                            crate::test_support::today(),
                            crate::test_support::now()
                        )
                    );
                }
            }

            // The fixture really holds what the checks above are about.
            let idx = migrated.index();
            let home = views::list_view(
                idx,
                &ListKey::Named("Home".into()),
                crate::test_support::today(),
                crate::test_support::now(),
            )
            .unwrap();
            assert_eq!(home.open.len(), 1);
            assert_eq!(
                home.open[0].subtasks.len(),
                2,
                "two open subtasks under the parent"
            );
            assert!(home.completed.iter().any(|t| t.title == "done parent"));
            let rule = |id| {
                idx.task(TaskId(u(id)))
                    .unwrap()
                    .repeat
                    .clone()
                    .expect("rule read back")
            };
            assert_eq!(
                rule(35).end,
                crate::model::RepeatEnd::On(NaiveDate::from_ymd_opt(2027, 1, 31).unwrap())
            );
            assert_eq!(rule(36).end, crate::model::RepeatEnd::After(10));
            assert_eq!(idx.task(TaskId(u(36))).unwrap().iter_count, 4);
            assert_eq!(
                idx.task(TaskId(u(31)))
                    .unwrap()
                    .repeat
                    .as_ref()
                    .unwrap()
                    .weekdays
                    .len(),
                2
            );
            assert_eq!(
                idx.task(TaskId(u(4))).unwrap().when,
                Some(crate::model::When::AllDay(
                    NaiveDate::from_ymd_opt(2026, 1, 20).unwrap()
                ))
            );
            assert_eq!(
                idx.task(TaskId(u(5))).unwrap().deadline,
                Some(NaiveDate::from_ymd_opt(2026, 3, 5).unwrap())
            );
            assert_eq!(
                idx.task(TaskId(u(2)))
                    .unwrap()
                    .starred_at
                    .unwrap()
                    .timestamp(),
                1_700_000_100
            );
            assert_eq!(
                idx.task(TaskId(u(7))).unwrap().google_id.as_deref(),
                Some("g-123")
            );
            assert_eq!(idx.meta.schema, 3);
            assert_eq!(idx.meta.my_tasks_name.as_deref(), Some("Inbox"));

            // Taskwarrior's own keys came through untouched.
            let tw: HashMap<String, String> =
                got.iter().find(|(id, _)| *id == u(47)).unwrap().1.clone();
            assert_eq!(tw["annotation_1700000900"], "sent the form");
            assert_eq!(tw["priority"], "H");
            assert_eq!(tw["tag_home"], "");
            let waiting = &got.iter().find(|(id, _)| *id == u(46)).unwrap().1;
            assert_eq!(waiting["wait"], "1893456000");
            assert_eq!(waiting["status"], "iterative");

            // And a second open finds nothing left to do: no operation at all.
            let ops = migrated.num_local_operations().await.unwrap();
            drop(migrated);
            let mut again = crate::store::Store::open(
                taskchampion::SqliteStorage::new(
                    _a.path().to_path_buf(),
                    taskchampion::storage::AccessMode::ReadWrite,
                    true,
                )
                .await
                .unwrap(),
                tz,
            )
            .await
            .unwrap();
            assert_eq!(again.num_local_operations().await.unwrap(), ops);
            assert!(
                plan(
                    &again
                        .export_all()
                        .await
                        .unwrap()
                        .into_iter()
                        .collect::<HashMap<_, _>>(),
                    tz
                )
                .is_empty()
            );
        }
    }
}
