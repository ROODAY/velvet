//! Translation between TaskChampion string maps and Velvet's typed records.

use crate::keys::*;
use crate::model::*;
use crate::tags::{alphabetical, tag_key, tag_name};
use crate::timed;
use chrono::DateTime;
use chrono_tz::Tz;
use std::collections::HashMap;
use taskchampion::{Operations, TaskData};
use uuid::Uuid;

// Records are short-lived parse results; boxing would only add noise at every use.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    Task(TaskRecord),
    List(ListRecord),
    Meta(MetaRecord),
    Ignored,
}

fn nonempty<'a>(m: &'a HashMap<String, String>, k: &str) -> Option<&'a str> {
    m.get(k).map(|s| s.as_str()).filter(|s| !s.is_empty())
}

fn task_id(m: &HashMap<String, String>, k: &str) -> Option<TaskId> {
    nonempty(m, k)
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(TaskId)
}

/// Interpret a TaskChampion map. Never fails: malformed fields are ignored.
pub fn parse_record(uuid: Uuid, data: &HashMap<String, String>, tz: Tz) -> Record {
    let status = data.get(STATUS).map(|s| s.as_str()).unwrap_or("");
    let kind = data.get(KIND).map(|s| s.as_str());
    let sort = data
        .get(SORT)
        .map(|s| SortMode::parse(s))
        .unwrap_or(SortMode::MyOrder);
    let order = nonempty(data, ORDER).map(str::to_string);

    // `velvet_kind` decides, whatever the status: Taskwarrior may complete or
    // reopen these records, and Velvet's next write puts the status right again.
    // Only `deleted` makes a list deleted. The settings record is never deleted.
    if kind == Some(KIND_LIST) || (kind.is_none() && status == STATUS_LIST) {
        return Record::List(ListRecord {
            uuid,
            name: data.get(LIST_NAME).cloned().unwrap_or_default(),
            order,
            sort,
            deleted: status == "deleted",
        });
    }
    if kind == Some(KIND_SETTINGS) || (kind.is_none() && status == STATUS_META) {
        return Record::Meta(MetaRecord {
            schema: nonempty(data, SCHEMA)
                .and_then(|s| s.parse().ok())
                .unwrap_or(2),
            my_tasks_name: nonempty(data, MY_TASKS_NAME).map(str::to_string),
            my_tasks_order: order,
            my_tasks_sort: sort,
            starred_sort: nonempty(data, STARRED_SORT)
                .map(SortMode::parse)
                .filter(|s| *s != SortMode::MyOrder)
                .unwrap_or(SortMode::StarredRecently),
        });
    }
    let iterative = status == STATUS_ITERATIVE;
    let status = match status {
        "pending" | "waiting" | STATUS_ITERATIVE => TaskStatus::Open,
        "completed" => TaskStatus::Completed,
        "deleted" => TaskStatus::Deleted,
        _ => return Record::Ignored,
    };
    let ts = |k: &str| nonempty(data, k).and_then(decode_ts);
    let entry = ts(ENTRY);
    // One device un-completed the task and another, later, completed it: the
    // status can say that it repeats while the rule is gone. `Some("")` keeps
    // that apart from a one-off.
    let iter = nonempty(data, ITER)
        .or(iterative.then_some(""))
        .map(str::to_string);
    // Starred iff `tag_starred` is there, so `task modify -starred` unstars.
    // Its time is `velvet_starred_at` when Velvet set the tag (empty value);
    // a tag Taskwarrior set ("x") may sit next to a time left from a star it
    // removed, so that one, like a time that doesn't decode, counts as
    // starred at `entry`, or the Unix epoch.
    let starred_at = data.get(TAG_STARRED).map(|tag| {
        tag.is_empty()
            .then(|| ts(STARRED_AT))
            .flatten()
            .or(entry)
            .unwrap_or(DateTime::UNIX_EPOCH)
    });
    let mut tags: Vec<String> = data
        .keys()
        .filter_map(|k| tag_name(k))
        .map(str::to_string)
        .collect();
    tags.sort_by(|a, b| alphabetical(a, b));
    Record::Task(TaskRecord {
        id: TaskId(uuid),
        title: data.get(DESCRIPTION).cloned().unwrap_or_default(),
        details: data.get(DETAILS).cloned().unwrap_or_default(),
        list: match nonempty(data, PROJECT) {
            Some(p) => ListKey::Named(p.to_string()),
            None => ListKey::MyTasks,
        },
        parent: task_id(data, PARENT),
        order,
        when: timed::decode(nonempty(data, SCHEDULED), nonempty(data, ALLDAY), tz),
        deadline: decode_deadline(nonempty(data, DUE), nonempty(data, DEADLINE), tz),
        starred_at,
        status,
        repeat: iter
            .as_deref()
            .and_then(|text| crate::model::RepeatRule::from_iter(text, tz)),
        iter,
        iter_type: nonempty(data, ITER_TYPE).map(str::to_string),
        iter_count: nonempty(data, ITER_COUNT)
            .and_then(|s| s.parse().ok())
            .unwrap_or(1),
        wait: ts(WAIT),
        entry,
        completed_at: ts(END),
        completed_with: task_id(data, COMPLETED_WITH),
        series_end: ts(SERIES_END),
        google_id: nonempty(data, GOOGLE_ID).map(str::to_string),
        nag: nonempty(data, NAG).and_then(decode_nag),
        priority: nonempty(data, PRIORITY).map(str::to_string),
        tags,
    })
}

type Fields = Vec<(&'static str, Option<String>)>;

fn some_nonempty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn task_fields(r: &TaskRecord, tz: Tz) -> Fields {
    let (scheduled, allday) = match &r.when {
        Some(d) => {
            let (scheduled, allday) = timed::encode(d, tz);
            (Some(scheduled), allday)
        }
        None => (None, None),
    };
    let (due, deadline) = match r.deadline {
        Some(d) => {
            let (due, deadline) = encode_deadline(d, tz);
            (Some(due), Some(deadline))
        }
        None => (None, None),
    };
    vec![
        (DESCRIPTION, Some(r.title.clone())),
        (
            STATUS,
            Some(
                match r.status {
                    TaskStatus::Open if r.iter.is_some() => STATUS_ITERATIVE,
                    TaskStatus::Open => "pending",
                    TaskStatus::Completed => "completed",
                    TaskStatus::Deleted => "deleted",
                }
                .to_string(),
            ),
        ),
        (
            PROJECT,
            match &r.list {
                ListKey::MyTasks => None,
                ListKey::Named(n) => some_nonempty(n),
            },
        ),
        (DETAILS, some_nonempty(&r.details)),
        (PARENT, r.parent.map(|p| p.to_string())),
        (ORDER, r.order.clone().filter(|s| !s.is_empty())),
        (SCHEDULED, scheduled),
        (ALLDAY, allday),
        (DUE, due),
        (DEADLINE, deadline),
        // Taskwarrior tag convention: presence with an empty value.
        (TAG_STARRED, r.starred_at.map(|_| String::new())),
        (STARRED_AT, r.starred_at.map(encode_ts)),
        (ENTRY, r.entry.map(encode_ts)),
        (END, r.completed_at.map(encode_ts)),
        (COMPLETED_WITH, r.completed_with.map(|p| p.to_string())),
        (SERIES_END, r.series_end.map(encode_ts)),
        (GOOGLE_ID, r.google_id.clone().filter(|s| !s.is_empty())),
        (NAG, r.nag.map(|m| m.to_string())),
        (PRIORITY, r.priority.clone()),
        (ITER, r.iter.clone().filter(|s| !s.is_empty())),
        (ITER_TYPE, r.iter_type.clone().filter(|s| !s.is_empty())),
        // `iter_count` goes with `iter`: it counts the instances of a series.
        (
            ITER_COUNT,
            r.iter
                .as_ref()
                .filter(|s| !s.is_empty())
                .map(|_| r.iter_count.to_string()),
        ),
    ]
}

/// Apply `fields`, writing only those that differ from `prev` (all when `prev`
/// is `None`). `None` values remove the key. Empty values are removed too,
/// except `tag_starred`, whose empty value is the tag marker.
fn apply(data: &mut TaskData, fields: Fields, prev: Option<Fields>, ops: &mut Operations) {
    for (i, (key, val)) in fields.into_iter().enumerate() {
        if let Some(p) = &prev
            && p[i].1 == val
        {
            continue;
        }
        let val = val.filter(|v| !v.is_empty() || key == TAG_STARRED);
        match val {
            Some(v) => {
                if data.get(key) != Some(v.as_str()) {
                    data.update(key, Some(v), ops);
                }
            }
            None => {
                if data.has(key) {
                    data.update(key, None, ops);
                }
            }
        }
    }
}

pub fn write_task_fields(
    data: &mut TaskData,
    rec: &TaskRecord,
    prev: Option<&TaskRecord>,
    tz: Tz,
    ops: &mut Operations,
) {
    apply(
        data,
        task_fields(rec, tz),
        prev.map(|p| task_fields(p, tz)),
        ops,
    );
    write_tags(data, &rec.tags, prev.map_or(&[], |p| &p.tags), ops);
}

/// Writes only the tags that differ from `prev`, with Taskwarrior's empty value.
fn write_tags(data: &mut TaskData, tags: &[String], prev: &[String], ops: &mut Operations) {
    for gone in prev.iter().filter(|t| !tags.contains(t)) {
        let key = tag_key(gone);
        if data.has(&key) {
            data.update(key, None, ops);
        }
    }
    for new in tags.iter().filter(|t| !prev.contains(t)) {
        let key = tag_key(new);
        if !data.has(&key) {
            data.update(key, Some(String::new()), ops);
        }
    }
}

fn list_fields(r: &ListRecord) -> Fields {
    vec![
        (KIND, Some(KIND_LIST.to_string())),
        (
            STATUS,
            Some(if r.deleted { "deleted" } else { STATUS_LIST }.to_string()),
        ),
        (
            DESCRIPTION,
            Some(format!("{LIST_DESCRIPTION_PREFIX}{}", r.name)),
        ),
        (LIST_NAME, Some(r.name.clone())),
        (ORDER, r.order.clone().filter(|s| !s.is_empty())),
        (SORT, Some(r.sort.as_str().to_string())),
    ]
}

pub fn write_list_fields(
    data: &mut TaskData,
    rec: &ListRecord,
    prev: Option<&ListRecord>,
    ops: &mut Operations,
) {
    apply(data, list_fields(rec), prev.map(list_fields), ops);
    repair_status(data, list_fields(rec), ops);
}

/// Taskwarrior may have completed, reopened or otherwise changed the status of
/// a list or settings record. Every Velvet write puts it back, even when the
/// parsed record did not change.
fn repair_status(data: &mut TaskData, fields: Fields, ops: &mut Operations) {
    if let Some((_, Some(want))) = fields.into_iter().find(|(k, _)| *k == STATUS)
        && data.get(STATUS) != Some(want.as_str())
    {
        data.update(STATUS, Some(want), ops);
    }
}

fn meta_fields(r: &MetaRecord) -> Fields {
    vec![
        (KIND, Some(KIND_SETTINGS.to_string())),
        (STATUS, Some(STATUS_META.to_string())),
        (DESCRIPTION, Some(SETTINGS_DESCRIPTION.to_string())),
        (SCHEMA, Some(r.schema.to_string())),
        (
            MY_TASKS_NAME,
            r.my_tasks_name.clone().filter(|s| !s.is_empty()),
        ),
        (ORDER, r.my_tasks_order.clone().filter(|s| !s.is_empty())),
        (SORT, Some(r.my_tasks_sort.as_str().to_string())),
        (
            STARRED_SORT,
            Some(r.starred_sort)
                .filter(|s| !matches!(s, SortMode::StarredRecently | SortMode::MyOrder))
                .map(|s| s.as_str().to_string()),
        ),
    ]
}

pub fn write_meta_fields(
    data: &mut TaskData,
    rec: &MetaRecord,
    prev: Option<&MetaRecord>,
    ops: &mut Operations,
) {
    apply(data, meta_fields(rec), prev.map(meta_fields), ops);
    repair_status(data, meta_fields(rec), ops);
}

/// Writes every meta field as a fresh operation, even where the value is
/// unchanged, so the new timestamps win a later merge. Absent values that are
/// already absent are skipped.
pub(crate) fn force_meta_fields(data: &mut TaskData, rec: &MetaRecord, ops: &mut Operations) {
    for (key, val) in meta_fields(rec) {
        let val = val.filter(|v| !v.is_empty());
        if val.is_none() && !data.has(key) {
            continue;
        }
        data.update(key, val, ops);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone, Utc};

    const LA: Tz = chrono_tz::America::Los_Angeles;

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn u(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn ts(s: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(s, 0).unwrap()
    }

    fn full_record() -> TaskRecord {
        TaskRecord {
            id: TaskId(u(1)),
            title: "Buy milk".into(),
            details: "2 litres".into(),
            list: ListKey::Named("Home".into()),
            parent: Some(TaskId(u(2))),
            order: Some("a0".into()),
            when: Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 3, 8).unwrap())),
            deadline: None,
            starred_at: Some(ts(1_700_000_100)),
            status: TaskStatus::Completed,
            repeat: None,
            iter: None,
            iter_type: None,
            iter_count: 1,
            wait: None,
            entry: Some(ts(1_700_000_000)),
            completed_at: Some(ts(1_700_000_200)),
            completed_with: Some(TaskId(u(3))),
            series_end: Some(ts(1_700_000_300)),
            google_id: Some("g123".into()),
            nag: None,
            priority: None,
            tags: vec![],
        }
    }

    fn to_map(d: &TaskData) -> HashMap<String, String> {
        d.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    #[test]
    fn parses_full_task() {
        let m = map(&[
            ("description", "Buy milk"),
            ("status", "completed"),
            ("project", "Home"),
            ("scheduled", "1772956800"),
            ("entry", "1700000000"),
            ("end", "1700000200"),
            ("tag_starred", ""),
            ("velvet_details", "2 litres"),
            ("velvet_parent", &u(2).to_string()),
            ("velvet_order", "a0"),
            ("velvet_allday", "2026-03-08"),
            ("velvet_starred_at", "1700000100"),
            ("velvet_completed_with", &u(3).to_string()),
            ("velvet_series_end", "1700000300"),
            ("velvet_google_id", "g123"),
        ]);
        assert_eq!(parse_record(u(1), &m, LA), Record::Task(full_record()));
    }

    #[test]
    fn stored_repeat_until_is_read_in_the_record_tz() {
        let until = |rule: &str, tz: Tz| {
            let m = map(&[
                ("description", "t"),
                ("status", "iterative"),
                ("iter", rule),
                ("iter_type", "fixed+"),
            ]);
            let Record::Task(t) = parse_record(u(1), &m, tz) else {
                panic!("expected task")
            };
            t.repeat.expect("rule parsed").end
        };
        let jan = |day| RepeatEnd::On(NaiveDate::from_ymd_opt(2027, 1, day).unwrap());
        // A foreign UTC UNTIL is 2027-01-01 21:00 in Los Angeles.
        assert_eq!(until("FREQ=DAILY;UNTIL=20270102T050000Z", LA), jan(1));
        // Velvet's legacy marker and plain dates keep their date.
        assert_eq!(until("FREQ=DAILY;UNTIL=20270101T235959Z", LA), jan(1));
        assert_eq!(until("FREQ=DAILY;UNTIL=20270101", LA), jan(1));
    }

    #[test]
    fn record_ignores_malformed_fields() {
        let m = map(&[
            ("description", "t"),
            ("status", "pending"),
            ("velvet_order", ""),
            ("scheduled", "garbage"),
        ]);
        let Record::Task(t) = parse_record(u(1), &m, LA) else {
            panic!("expected task")
        };
        assert_eq!(t.order, None);
        assert_eq!(t.when, None);
        assert_eq!(t.title, "t");
    }

    #[test]
    fn date_not_read_from_due() {
        let m = map(&[
            ("description", "t"),
            ("status", "pending"),
            ("due", "1772985600"),
        ]);
        let Record::Task(t) = parse_record(u(1), &m, LA) else {
            panic!("expected task")
        };
        assert_eq!(t.when, None);
    }

    #[test]
    fn status_mapping() {
        let st = |s: &str| parse_record(u(1), &map(&[("status", s), ("description", "x")]), LA);
        let task_status = |s: &str| match st(s) {
            Record::Task(t) => t.status,
            other => panic!("{s}: {other:?}"),
        };
        assert_eq!(task_status("pending"), TaskStatus::Open);
        assert_eq!(task_status("waiting"), TaskStatus::Open);
        assert_eq!(task_status("completed"), TaskStatus::Completed);
        assert_eq!(task_status("deleted"), TaskStatus::Deleted);
        let m = map(&[
            ("status", "prio-list"),
            ("velvet_name", "Home"),
            ("velvet_sort", "date"),
            ("velvet_order", "b"),
        ]);
        assert_eq!(
            parse_record(u(9), &m, LA),
            Record::List(ListRecord {
                uuid: u(9),
                name: "Home".into(),
                order: Some("b".into()),
                sort: SortMode::Date,
                deleted: false
            })
        );
        assert!(matches!(
            parse_record(u(9), &map(&[("status", "prio-meta")]), LA),
            Record::Meta(_)
        ));
        assert_eq!(task_status("iterative"), TaskStatus::Open);
        for s in ["recurring", "", "whatever"] {
            assert_eq!(st(s), Record::Ignored, "{s}");
        }
    }

    #[test]
    fn iterative_task_reads_its_rule_and_count() {
        let rec = |pairs: &[(&str, &str)]| {
            let mut all = vec![("description", "t"), ("status", "iterative")];
            all.extend_from_slice(pairs);
            let Record::Task(t) = parse_record(u(1), &map(&all), LA) else {
                panic!("expected task")
            };
            t
        };
        let t = rec(&[
            ("iter", "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO"),
            ("iter_type", "fixed+"),
            ("iter_count", "4"),
            ("wait", "1700000000"),
        ]);
        assert_eq!(t.status, TaskStatus::Open);
        assert_eq!(t.iter.as_deref(), Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO"));
        assert_eq!(t.iter_type.as_deref(), Some("fixed+"));
        assert_eq!(t.iter_count, 4);
        assert_eq!(t.wait, Some(ts(1_700_000_000)));
        assert_eq!(t.repeat.as_ref().unwrap().interval, 2);
        // Shorthand is kept as text; no typed rule. A bad count reads as 1.
        let t = rec(&[("iter", "every monday"), ("iter_count", "x")]);
        assert_eq!(t.iter.as_deref(), Some("every monday"));
        assert_eq!((t.repeat, t.iter_count), (None, 1));
    }

    #[test]
    fn open_task_with_iter_is_written_iterative() {
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        let mut rec = full_record();
        rec.status = TaskStatus::Open;
        rec.completed_at = None;
        rec.iter = Some("FREQ=DAILY;INTERVAL=1".into());
        rec.iter_type = Some("fixed+".into());
        rec.iter_count = 3;
        write_task_fields(&mut d, &rec, None, LA, &mut ops);
        assert_eq!(d.get("status"), Some("iterative"));
        assert_eq!(d.get("iter"), Some("FREQ=DAILY;INTERVAL=1"));
        assert_eq!(d.get("iter_type"), Some("fixed+"));
        assert_eq!(d.get("iter_count"), Some("3"));
        // Dropping the rule makes it pending again and drops the series keys.
        let mut one_off = rec.clone();
        one_off.iter = None;
        one_off.iter_type = None;
        write_task_fields(&mut d, &one_off, Some(&rec), LA, &mut ops);
        assert_eq!(d.get("status"), Some("pending"));
        assert!(!d.has("iter") && !d.has("iter_type") && !d.has("iter_count"));
    }

    #[test]
    fn list_record_deleted() {
        let m = map(&[
            ("velvet_kind", "list"),
            ("status", "deleted"),
            ("velvet_name", "Old"),
        ]);
        let Record::List(l) = parse_record(u(5), &m, LA) else {
            panic!("expected list")
        };
        assert!(l.deleted);
        assert_eq!(l.name, "Old");
    }

    #[test]
    fn bare_starred_tag_counts_as_starred() {
        let m = map(&[
            ("status", "pending"),
            ("tag_starred", ""),
            ("entry", "1700000000"),
        ]);
        let Record::Task(t) = parse_record(u(1), &m, LA) else {
            panic!()
        };
        assert_eq!(t.starred_at, Some(ts(1_700_000_000)));
    }

    fn starred_at(pairs: &[(&str, &str)]) -> Option<DateTime<Utc>> {
        let mut all = vec![("status", "pending"), ("entry", "1700000000")];
        all.extend_from_slice(pairs);
        let Record::Task(t) = parse_record(u(1), &map(&all), LA) else {
            panic!("expected task")
        };
        t.starred_at
    }

    #[test]
    fn the_starred_tag_decides_whether_a_task_is_starred() {
        // Velvet's star: the empty tag and its time.
        let both = [("tag_starred", ""), ("velvet_starred_at", "1700000100")];
        assert_eq!(starred_at(&both), Some(ts(1_700_000_100)));
        // `task modify -starred` removes only the tag: not starred.
        assert_eq!(starred_at(&[("velvet_starred_at", "1700000100")]), None);
        // `task modify +starred` writes "x": starred at the task's creation.
        assert_eq!(starred_at(&[("tag_starred", "x")]), Some(ts(1_700_000_000)));
        // Unstarred, then starred again, in Taskwarrior: Velvet's old time is
        // stale, so the task counts as starred at its creation.
        let again = [("tag_starred", "x"), ("velvet_starred_at", "1700000100")];
        assert_eq!(starred_at(&again), Some(ts(1_700_000_000)));
        // A tag whose time doesn't decode: at the task's creation.
        let bad = [("tag_starred", ""), ("velvet_starred_at", "soon")];
        assert_eq!(starred_at(&bad), Some(ts(1_700_000_000)));
        // Without `entry` either: the Unix epoch.
        let m = map(&[("status", "pending"), ("tag_starred", "x")]);
        let Record::Task(t) = parse_record(u(1), &m, LA) else {
            panic!("expected task")
        };
        assert_eq!(t.starred_at, Some(DateTime::UNIX_EPOCH));
    }

    #[test]
    fn write_then_parse_roundtrip() {
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        let rec = full_record();
        write_task_fields(&mut d, &rec, None, LA, &mut ops);
        assert_eq!(d.get("tag_starred"), Some(""));
        assert_eq!(d.get("status"), Some("completed"));
        assert_eq!(d.get("velvet_allday"), Some("2026-03-08"));
        assert_eq!(parse_record(u(1), &to_map(&d), LA), Record::Task(rec));
    }

    #[test]
    fn minimal_task_roundtrip_has_no_optional_keys() {
        let rec = TaskRecord {
            id: TaskId(u(1)),
            title: "x".into(),
            details: String::new(),
            list: ListKey::MyTasks,
            parent: None,
            order: None,
            when: Some(When::At(ts(1_700_000_000))),
            deadline: None,
            starred_at: None,
            status: TaskStatus::Open,
            repeat: None,
            iter: None,
            iter_type: None,
            iter_count: 1,
            wait: None,
            entry: None,
            completed_at: None,
            completed_with: None,
            series_end: None,
            google_id: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        write_task_fields(&mut d, &rec, None, LA, &mut ops);
        let mut keys: Vec<_> = d.properties().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            ["description", "scheduled", "status", "velvet_allday"]
        );
        assert_eq!(parse_record(u(1), &to_map(&d), LA), Record::Task(rec));
    }

    #[test]
    fn timed_due_is_not_rewritten_by_an_unrelated_edit() {
        // 2026-03-05 15:00 in Los Angeles (UTC-8).
        let due = Utc
            .with_ymd_and_hms(2026, 3, 5, 23, 0, 0)
            .unwrap()
            .timestamp()
            .to_string();
        let m = map(&[("description", "t"), ("status", "pending"), ("due", &due)]);
        let Record::Task(prev) = parse_record(u(1), &m, LA) else {
            panic!("expected task")
        };
        assert_eq!(prev.deadline, NaiveDate::from_ymd_opt(2026, 3, 5));
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        for (k, v) in &m {
            d.update(k, Some(v.clone()), &mut ops);
        }
        let mut next = prev.clone();
        next.title = "renamed".into();
        let mut ops2 = Operations::new();
        write_task_fields(&mut d, &next, Some(&prev), LA, &mut ops2);
        assert_eq!(d.get("due"), Some(due.as_str()));
        assert_eq!(d.get("velvet_deadline"), None);
        assert_eq!(d.get("description"), Some("renamed"));
    }

    #[test]
    fn write_only_changed_fields_and_removes() {
        let prev = full_record();
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        write_task_fields(&mut d, &prev, None, LA, &mut ops);

        let mut next = prev.clone();
        next.title = "Buy oat milk".into();
        next.when = None;
        next.starred_at = None;
        next.list = ListKey::MyTasks;
        let mut ops2 = Operations::new();
        write_task_fields(&mut d, &next, Some(&prev), LA, &mut ops2);

        let mut touched: Vec<String> = ops2
            .iter()
            .map(|o| match o {
                taskchampion::Operation::Update { property, .. } => property.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        touched.sort();
        assert_eq!(
            touched,
            [
                "description",
                "project",
                "scheduled",
                "tag_starred",
                "velvet_allday",
                "velvet_starred_at"
            ]
        );
        assert_eq!(parse_record(u(1), &to_map(&d), LA), Record::Task(next));
    }

    #[test]
    fn list_roundtrip_and_delete() {
        let rec = ListRecord {
            uuid: u(7),
            name: "Home".into(),
            order: Some("m".into()),
            sort: SortMode::StarredRecently,
            deleted: false,
        };
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(7), &mut ops);
        write_list_fields(&mut d, &rec, None, &mut ops);
        assert_eq!(d.get("status"), Some("prio-list"));
        assert_eq!(d.get("velvet_kind"), Some("list"));
        assert_eq!(
            parse_record(u(7), &to_map(&d), LA),
            Record::List(rec.clone())
        );

        let gone = ListRecord {
            deleted: true,
            ..rec.clone()
        };
        write_list_fields(&mut d, &gone, Some(&rec), &mut ops);
        assert_eq!(d.get("status"), Some("deleted"));
        assert_eq!(parse_record(u(7), &to_map(&d), LA), Record::List(gone));
    }

    #[test]
    fn meta_roundtrip() {
        let rec = MetaRecord {
            schema: 2,
            my_tasks_name: Some("Inbox".into()),
            my_tasks_order: Some("c".into()),
            my_tasks_sort: SortMode::Date,
            starred_sort: SortMode::Deadline,
        };
        let mut ops = Operations::new();
        let mut d = TaskData::create(META_UUID, &mut ops);
        write_meta_fields(&mut d, &rec, None, &mut ops);
        assert_eq!(d.get("status"), Some("prio-meta"));
        assert_eq!(d.get("velvet_starred_sort"), Some("deadline"));
        assert_eq!(d.get("velvet_kind"), Some("settings"));
        assert_eq!(
            parse_record(META_UUID, &to_map(&d), LA),
            Record::Meta(rec.clone())
        );
        let next = MetaRecord {
            my_tasks_name: None,
            ..rec.clone()
        };
        write_meta_fields(&mut d, &next, Some(&rec), &mut ops);
        assert_eq!(d.get("velvet_my_tasks_name"), None);
        assert_eq!(parse_record(META_UUID, &to_map(&d), LA), Record::Meta(next));
    }

    /// Starred's sort: a settings record from before it (or with a value this
    /// version can't use) reads as Starred recently, which isn't written.
    #[test]
    fn meta_starred_sort_defaults_to_recently() {
        let old = map(&[
            ("velvet_kind", "settings"),
            ("status", "prio-meta"),
            ("velvet_schema", "3"),
            ("velvet_sort", "date"),
        ]);
        let Record::Meta(m) = parse_record(META_UUID, &old, LA) else {
            panic!("expected the settings record");
        };
        assert_eq!(m.starred_sort, SortMode::StarredRecently);
        assert_eq!(m.my_tasks_sort, SortMode::Date);
        for bad in ["my_order", "sideways", ""] {
            let mut m2 = old.clone();
            m2.insert("velvet_starred_sort".into(), bad.into());
            let Record::Meta(m) = parse_record(META_UUID, &m2, LA) else {
                panic!("expected the settings record");
            };
            assert_eq!(m.starred_sort, SortMode::StarredRecently, "{bad:?}");
        }
        let mut ops = Operations::new();
        let mut d = TaskData::create(META_UUID, &mut ops);
        write_meta_fields(&mut d, &MetaRecord::default(), None, &mut ops);
        assert_eq!(d.get("velvet_starred_sort"), None);
        let titled = MetaRecord {
            starred_sort: SortMode::Title,
            ..MetaRecord::default()
        };
        write_meta_fields(&mut d, &titled, Some(&MetaRecord::default()), &mut ops);
        assert_eq!(d.get("velvet_starred_sort"), Some("title"));
        // Back to the default removes the key.
        write_meta_fields(&mut d, &MetaRecord::default(), Some(&titled), &mut ops);
        assert_eq!(d.get("velvet_starred_sort"), None);
    }

    #[test]
    fn list_record_round_trip_new_keys() {
        let rec = ListRecord {
            uuid: u(7),
            name: "Groceries".into(),
            order: Some("m".into()),
            sort: SortMode::Title,
            deleted: false,
        };
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(7), &mut ops);
        write_list_fields(&mut d, &rec, None, &mut ops);
        assert_eq!(d.get("velvet_kind"), Some("list"));
        assert_eq!(d.get("velvet_name"), Some("Groceries"));
        assert_eq!(d.get("description"), Some("Velvet list: Groceries"));
        assert_eq!(d.get("status"), Some("prio-list"));
        assert_eq!(parse_record(u(7), &to_map(&d), LA), Record::List(rec));
    }

    #[test]
    fn list_record_completed_by_taskwarrior_still_a_list() {
        let m = map(&[
            ("velvet_kind", "list"),
            ("status", "completed"),
            ("velvet_name", "X"),
            ("description", "Velvet list: X"),
        ]);
        let rec = parse_record(u(7), &m, LA);
        let Record::List(l) = &rec else {
            panic!("expected list, got {rec:?}")
        };
        assert!(!l.deleted);
        assert_eq!(l.name, "X");
        // Any non-deleted status parses as a live list.
        for st in ["pending", "waiting", "prio-list"] {
            let mut m2 = m.clone();
            m2.insert("status".into(), st.into());
            assert!(matches!(
                parse_record(u(7), &m2, LA),
                Record::List(ListRecord { deleted: false, .. })
            ));
        }
        // A write with no field changes repairs the status.
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(7), &mut ops);
        for (k, v) in &m {
            d.update(k.as_str(), Some(v.clone()), &mut ops);
        }
        let Record::List(l) = rec else { unreachable!() };
        write_list_fields(&mut d, &l, Some(&l), &mut ops);
        assert_eq!(d.get("status"), Some("prio-list"));
    }

    #[test]
    fn settings_record_description_and_schema() {
        let rec = MetaRecord::default();
        assert_eq!(rec.schema, 3);
        let mut ops = Operations::new();
        let mut d = TaskData::create(META_UUID, &mut ops);
        write_meta_fields(&mut d, &rec, None, &mut ops);
        assert_eq!(d.get("velvet_schema"), Some("3"));
        assert_eq!(d.get("velvet_kind"), Some("settings"));
        assert_eq!(d.get("description"), Some("Velvet settings"));
        assert_eq!(d.get("status"), Some("prio-meta"));
        // The settings record is never deleted: a Taskwarrior status does not matter.
        let mut m = to_map(&d);
        m.insert("status".into(), "deleted".into());
        assert!(matches!(parse_record(META_UUID, &m, LA), Record::Meta(_)));
    }

    #[test]
    fn unknown_keys_untouched_by_write() {
        let rec = TaskRecord {
            id: TaskId(u(1)),
            title: "old".into(),
            details: String::new(),
            list: ListKey::MyTasks,
            parent: None,
            order: None,
            when: None,
            deadline: None,
            starred_at: None,
            status: TaskStatus::Open,
            repeat: None,
            iter: None,
            iter_type: None,
            iter_count: 1,
            wait: None,
            entry: None,
            completed_at: None,
            completed_with: None,
            series_end: None,
            google_id: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        let others = [
            ("priority", "H"),
            ("tag_work", ""),
            ("annotation_1", "a"),
            ("depends", "u"),
            ("dep_u", "x"),
            ("myuda", "v"),
            ("wait", "1700000000"),
        ];
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        write_task_fields(&mut d, &rec, None, LA, &mut ops);
        for (k, v) in others {
            d.update(k, Some(v.to_string()), &mut ops);
        }
        let mut next = rec.clone();
        next.title = "new".into();
        let mut write_ops = Operations::new();
        write_task_fields(&mut d, &next, Some(&rec), LA, &mut write_ops);
        // Op level: the write is exactly one update of `description`.
        let touched: Vec<String> = write_ops
            .iter()
            .map(|o| match o {
                taskchampion::Operation::Update { property, .. } => property.clone(),
                other => panic!("unexpected op {other:?}"),
            })
            .collect();
        assert_eq!(touched, ["description"]);
        assert_eq!(d.get("description"), Some("new"));
        for (k, v) in others {
            assert_eq!(d.get(k), Some(v), "{k}");
        }
        // Even a write with no previous record (every field, for a new task)
        // never touches them. `priority` is one of the fields.
        let others = &others[1..];
        let mut full_ops = Operations::new();
        write_task_fields(&mut d, &next, None, LA, &mut full_ops);
        for o in full_ops.iter() {
            if let taskchampion::Operation::Update { property, .. } = o {
                assert!(!others.iter().any(|(k, _)| k == property), "{property}");
            }
        }
        for (k, v) in others {
            assert_eq!(d.get(k), Some(*v), "{k}");
        }
    }
}
