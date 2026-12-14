//! Translation between TaskChampion string maps and Velvet's typed records.

use crate::keys::*;
use crate::model::*;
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

    if kind == Some(KIND_LIST) || (kind.is_none() && status == STATUS_LIST) {
        return Record::List(ListRecord {
            uuid,
            name: data.get(DESCRIPTION).cloned().unwrap_or_default(),
            order,
            sort,
            deleted: status == "deleted",
        });
    }
    if kind == Some(KIND_META) || (kind.is_none() && status == STATUS_META) {
        return Record::Meta(MetaRecord {
            schema: nonempty(data, SCHEMA)
                .and_then(|s| s.parse().ok())
                .unwrap_or(2),
            my_tasks_name: nonempty(data, MY_TASKS_NAME).map(str::to_string),
            my_tasks_order: order,
            my_tasks_sort: sort,
        });
    }
    let status = match status {
        "pending" | "waiting" => TaskStatus::Open,
        "completed" => TaskStatus::Completed,
        "deleted" => TaskStatus::Deleted,
        _ => return Record::Ignored,
    };
    let ts = |k: &str| nonempty(data, k).and_then(decode_ts);
    let entry = ts(ENTRY);
    // Starred iff `prio.starred_at` decodes. A bare `tag_starred` (set by
    // another Taskwarrior client) counts as starred at `entry`, or the Unix epoch.
    let starred_at = ts(STARRED_AT).or_else(|| {
        data.contains_key(TAG_STARRED)
            .then(|| entry.unwrap_or(DateTime::UNIX_EPOCH))
    });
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
        when: decode_when(nonempty(data, SCHEDULED), nonempty(data, ALLDAY), tz),
        deadline: decode_deadline(nonempty(data, DEADLINE)),
        starred_at,
        status,
        repeat: nonempty(data, REPEAT).and_then(|s| RepeatRule::from_rrule(s, tz).ok()),
        repeat_count: nonempty(data, REPEAT_COUNT)
            .and_then(|s| s.parse().ok())
            .filter(|n| *n >= 1)
            .unwrap_or(1),
        entry,
        completed_at: ts(END),
        completed_with: task_id(data, COMPLETED_WITH),
        prev: task_id(data, PREV),
        google_id: nonempty(data, GOOGLE_ID).map(str::to_string),
    })
}

type Fields = Vec<(&'static str, Option<String>)>;

fn some_nonempty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn task_fields(r: &TaskRecord, tz: Tz) -> Fields {
    let (scheduled, allday) = match &r.when {
        Some(d) => {
            let (scheduled, allday) = encode_when(d, tz);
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
        (REPEAT, r.repeat.as_ref().map(RepeatRule::to_rrule)),
        (
            REPEAT_COUNT,
            (r.repeat_count != 1).then(|| r.repeat_count.to_string()),
        ),
        (ENTRY, r.entry.map(encode_ts)),
        (END, r.completed_at.map(encode_ts)),
        (COMPLETED_WITH, r.completed_with.map(|p| p.to_string())),
        (PREV, r.prev.map(|p| p.to_string())),
        (GOOGLE_ID, r.google_id.clone().filter(|s| !s.is_empty())),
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
}

fn list_fields(r: &ListRecord) -> Fields {
    vec![
        (KIND, Some(KIND_LIST.to_string())),
        (
            STATUS,
            Some(if r.deleted { "deleted" } else { STATUS_LIST }.to_string()),
        ),
        (DESCRIPTION, Some(r.name.clone())),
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
}

fn meta_fields(r: &MetaRecord) -> Fields {
    vec![
        (KIND, Some(KIND_META.to_string())),
        (STATUS, Some(STATUS_META.to_string())),
        (SCHEMA, Some(r.schema.to_string())),
        (
            MY_TASKS_NAME,
            r.my_tasks_name.clone().filter(|s| !s.is_empty()),
        ),
        (ORDER, r.my_tasks_order.clone().filter(|s| !s.is_empty())),
        (SORT, Some(r.my_tasks_sort.as_str().to_string())),
    ]
}

pub fn write_meta_fields(
    data: &mut TaskData,
    rec: &MetaRecord,
    prev: Option<&MetaRecord>,
    ops: &mut Operations,
) {
    apply(data, meta_fields(rec), prev.map(meta_fields), ops);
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
    use chrono::{NaiveDate, TimeZone, Utc, Weekday};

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
            repeat: Some(RepeatRule {
                freq: Freq::Weekly,
                interval: 2,
                weekdays: vec![Weekday::Mon, Weekday::Wed],
                monthly: None,
                end: RepeatEnd::After(5),
            }),
            repeat_count: 3,
            entry: Some(ts(1_700_000_000)),
            completed_at: Some(ts(1_700_000_200)),
            completed_with: Some(TaskId(u(3))),
            prev: Some(TaskId(u(4))),
            google_id: Some("g123".into()),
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
            ("scheduled", "1772985600"),
            ("entry", "1700000000"),
            ("end", "1700000200"),
            ("tag_starred", ""),
            ("prio.details", "2 litres"),
            ("prio.parent", &u(2).to_string()),
            ("prio.order", "a0"),
            ("prio.allday", "2026-03-08"),
            ("prio.starred_at", "1700000100"),
            ("prio.completed_with", &u(3).to_string()),
            ("prio.prev", &u(4).to_string()),
            (
                "prio.repeat",
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=5;WKST=MO",
            ),
            ("prio.repeat_count", "3"),
            ("prio.google_id", "g123"),
        ]);
        assert_eq!(parse_record(u(1), &m, LA), Record::Task(full_record()));
    }

    #[test]
    fn stored_repeat_until_is_read_in_the_record_tz() {
        let until = |rule: &str, tz: Tz| {
            let m = map(&[
                ("description", "t"),
                ("status", "pending"),
                ("prio.repeat", rule),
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
            ("prio.order", ""),
            ("prio.repeat", "NOT A RULE"),
            ("prio.repeat_count", "x"),
            ("scheduled", "garbage"),
        ]);
        let Record::Task(t) = parse_record(u(1), &m, LA) else {
            panic!("expected task")
        };
        assert_eq!(t.order, None);
        assert_eq!(t.repeat, None);
        assert_eq!(t.repeat_count, 1);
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
            ("description", "Home"),
            ("prio.sort", "date"),
            ("prio.order", "b"),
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
        for s in ["recurring", "iterative", "", "whatever"] {
            assert_eq!(st(s), Record::Ignored, "{s}");
        }
    }

    #[test]
    fn list_record_deleted() {
        let m = map(&[
            ("prio.kind", "list"),
            ("status", "deleted"),
            ("description", "Old"),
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

    #[test]
    fn write_then_parse_roundtrip() {
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        let rec = full_record();
        write_task_fields(&mut d, &rec, None, LA, &mut ops);
        assert_eq!(d.get("tag_starred"), Some(""));
        assert_eq!(d.get("status"), Some("completed"));
        assert_eq!(d.get("prio.allday"), Some("2026-03-08"));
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
            repeat_count: 1,
            entry: None,
            completed_at: None,
            completed_with: None,
            prev: None,
            google_id: None,
        };
        let mut ops = Operations::new();
        let mut d = TaskData::create(u(1), &mut ops);
        write_task_fields(&mut d, &rec, None, LA, &mut ops);
        let mut keys: Vec<_> = d.properties().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["description", "scheduled", "status"]);
        assert_eq!(parse_record(u(1), &to_map(&d), LA), Record::Task(rec));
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
                "prio.allday",
                "prio.starred_at",
                "project",
                "scheduled",
                "tag_starred"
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
        assert_eq!(d.get("prio.kind"), Some("list"));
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
        };
        let mut ops = Operations::new();
        let mut d = TaskData::create(META_UUID, &mut ops);
        write_meta_fields(&mut d, &rec, None, &mut ops);
        assert_eq!(d.get("status"), Some("prio-meta"));
        assert_eq!(d.get("prio.kind"), Some("meta"));
        assert_eq!(
            parse_record(META_UUID, &to_map(&d), LA),
            Record::Meta(rec.clone())
        );
        let next = MetaRecord {
            my_tasks_name: None,
            ..rec.clone()
        };
        write_meta_fields(&mut d, &next, Some(&rec), &mut ops);
        assert_eq!(d.get("prio.my_tasks_name"), None);
        assert_eq!(parse_record(META_UUID, &to_map(&d), LA), Record::Meta(next));
    }
}
