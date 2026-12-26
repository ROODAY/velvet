//! The successor of a completed repeating task, built as TaskChampion builds it.
//!
//! Ported from TaskChampion 3.2.0 (https://github.com/GothenburgBitFactory/taskchampion,
//! MIT license, (c) Dustin J. Mitchell and contributors): `Task::spawn_successor`
//! and the tail of `Task::set_iterative_completed` in `src/task/task.rs`. The
//! successor's id, the keys it copies and drops, and the dates it shifts are
//! the same; `tests/iter_parity.rs` compares the two maps key for key. The one
//! addition is Velvet's: its day keys move with the dates (`move_day_keys`).

use crate::error::{Result, VelvetError as Error};
use crate::iter::{IterType, next_anchor, shift_date, shift_days};
use crate::keys::{ALLDAY, DEADLINE, ITERATIVE_NAMESPACE, decode_deadline, decode_when};
use crate::model::When;
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use std::collections::HashMap;
use uuid::Uuid;

/// What completing an iterative task changes.
#[derive(Debug, PartialEq, Eq)]
pub struct CompletedIterative {
    /// Key changes for the completed task (`None` removes the key):
    /// `status=completed`, `end=now`, `iter` and `iter_type` removed.
    pub completed: Vec<(String, Option<String>)>,
    /// The next occurrence: its id and full map. `None` when the series has ended.
    pub successor: Option<(Uuid, HashMap<String, String>)>,
}

/// The id of the successor of the task `completed`.
pub fn successor_id(completed: Uuid) -> Uuid {
    Uuid::new_v5(&ITERATIVE_NAMESPACE, completed.as_bytes())
}

/// A date key as TaskChampion reads it: epoch seconds; anything else is absent.
fn date(map: &HashMap<String, String>, key: &str) -> Option<DateTime<Utc>> {
    let secs = map.get(key)?.parse::<i64>().ok()?;
    Utc.timestamp_opt(secs, 0).single()
}

/// Complete the iterative task `uuid` (map `completed`) at `now`, in `tz`.
///
/// Errors, as TaskChampion does, when `iter_type` is missing or unknown, `iter`
/// is missing or unparseable, `iter_count` is not a number, or there is no
/// `due`, `scheduled` or `wait` to schedule from.
pub fn complete_iterative(
    completed: &HashMap<String, String>,
    uuid: Uuid,
    now: DateTime<Utc>,
    tz: chrono_tz::Tz,
) -> Result<CompletedIterative> {
    let iter_type = match completed.get("iter_type") {
        Some(t) => IterType::parse(t)
            .ok_or_else(|| Error::InvalidInput(format!("Couldn't parse iter type {t}")))?,
        None => {
            return Err(Error::InvalidInput(format!(
                "Task {uuid}: has no iter_type. Set it to fixed, fixed+ or chained."
            )));
        }
    };
    let iter = completed.get("iter").ok_or_else(|| {
        Error::InvalidInput(format!("Task {uuid}: has iterative status but no iter."))
    })?;
    let due = date(completed, "due");
    let scheduled = date(completed, "scheduled");
    let wait = date(completed, "wait");
    let anchor = due.or(scheduled).or(wait).ok_or_else(|| {
        Error::InvalidInput(format!(
            "Task {uuid}: has no due, scheduled or wait date to schedule from."
        ))
    })?;
    let pos = match completed.get("iter_count") {
        Some(s) => s.parse::<u32>().map_err(|e| {
            Error::InvalidInput(format!(
                "Task {uuid}: iter_count {s:?} is not a number ({e})."
            ))
        })?,
        None => 1,
    };
    let now_secs = Utc
        .timestamp_opt(now.timestamp(), 0)
        .single()
        .unwrap_or(now);

    let successor = match next_anchor(iter, iter_type, anchor, now, pos, tz)? {
        None => None,
        Some(next) => {
            let mut map = HashMap::new();
            for (k, v) in completed {
                let set_below = matches!(
                    k.as_str(),
                    "status"
                        | "modified"
                        | "end"
                        | "start"
                        | "due"
                        | "scheduled"
                        | "wait"
                        | "entry"
                        | "iter_count"
                        | "until"
                ) || k.starts_with("dep_")
                    || k.starts_with("annotation_");
                if !set_below {
                    map.insert(k.clone(), v.clone());
                }
            }
            map.insert("status".into(), "iterative".into());
            map.insert("iter_count".into(), pos.saturating_add(1).to_string());
            let shift = |d: DateTime<Utc>| shift_date(d, anchor, next, tz).timestamp().to_string();
            for (key, value) in [("due", due), ("scheduled", scheduled), ("wait", wait)] {
                if let Some(d) = value {
                    map.insert(key.into(), shift(d));
                }
            }
            if let Some(until) = date(completed, "until") {
                map.insert("until".into(), shift(until));
            }
            map.insert("entry".into(), now_secs.timestamp().to_string());
            map.insert("modified".into(), now_secs.timestamp().to_string());
            move_day_keys(completed, &mut map, tz);
            Some((successor_id(uuid), map))
        }
    };

    Ok(CompletedIterative {
        completed: vec![
            ("status".into(), Some("completed".into())),
            ("end".into(), Some(now_secs.timestamp().to_string())),
            ("iter".into(), None),
            ("iter_type".into(), None),
        ],
        successor,
    })
}

/// Moves every date of a task's map by whole days: a missed repeat that takes
/// the date it shows (see `crate::current`).
pub(crate) fn move_dates(map: &mut HashMap<String, String>, days: i64, tz: chrono_tz::Tz) {
    let before = map.clone();
    for key in ["due", "scheduled", "wait", "until"] {
        if let Some(d) = date(&before, key) {
            map.insert(key.into(), shift_days(d, days, tz).timestamp().to_string());
        }
    }
    move_day_keys(&before, map, tz);
}

/// Velvet's own addition to TaskChampion's successor: the day keys
/// (`velvet_allday`, `velvet_deadline`) move with the dates they describe.
/// A key copied unchanged would name the completed instance's day, and in
/// UTC+12 to +14 it can still agree with the new timestamp and win.
///
/// A key moves by as many local days as its timestamp did, and only when it
/// was the day the completed task showed; a key that no longer agreed is
/// left as TaskChampion copies it.
fn move_day_keys(
    completed: &HashMap<String, String>,
    successor: &mut HashMap<String, String>,
    tz: chrono_tz::Tz,
) {
    fn get<'a>(m: &'a HashMap<String, String>, k: &str) -> Option<&'a str> {
        m.get(k).map(String::as_str)
    }
    let day = |s: &str| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok();
    let local = |m: &HashMap<String, String>, k: &str| {
        date(m, k).map(|t| t.with_timezone(&tz).date_naive())
    };
    let moved = |key: &str, stamp: &str, shown: Option<NaiveDate>| {
        let old = get(completed, key).and_then(day)?;
        if shown != Some(old) {
            return None;
        }
        let by = local(successor, stamp)? - local(completed, stamp)?;
        Some((old + by).format("%Y-%m-%d").to_string())
    };
    let shown_when = match decode_when(get(completed, "scheduled"), get(completed, ALLDAY), tz) {
        Some(When::AllDay(d)) => Some(d),
        _ => None,
    };
    let shown_deadline = decode_deadline(get(completed, "due"), get(completed, DEADLINE), tz);
    let updates = [
        (ALLDAY, moved(ALLDAY, "scheduled", shown_when)),
        (DEADLINE, moved(DEADLINE, "due", shown_deadline)),
    ];
    for (key, value) in updates {
        if let Some(v) = value {
            successor.insert(key.into(), v);
        }
    }
    crate::timed::follow(completed, successor);
}

#[cfg(test)]
mod test {
    use super::*;
    use chrono_tz::UTC;

    fn m(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn at(secs: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(secs, 0).unwrap()
    }

    const DAY: i64 = 86_400;

    #[test]
    fn successor_copies_unknown_keys_drops_deps_and_annotations() {
        let map = m(&[
            ("status", "iterative"),
            ("description", "x"),
            ("due", "1000000"),
            ("iter", "daily"),
            ("iter_type", "fixed"),
            ("priority", "H"),
            ("tag_x", ""),
            ("velvet_details", "d"),
            ("myuda", "v"),
            ("annotation_5", "a"),
            ("dep_u", "x"),
            ("depends", "u"),
            ("start", "1"),
        ]);
        let r = complete_iterative(&map, Uuid::new_v4(), at(0), UTC).unwrap();
        let (_, s) = r.successor.unwrap();
        for k in [
            "priority",
            "tag_x",
            "velvet_details",
            "myuda",
            "description",
        ] {
            assert_eq!(s.get(k), map.get(k), "{k}");
        }
        for k in ["annotation_5", "dep_u", "start"] {
            assert!(!s.contains_key(k), "{k}");
        }
        // TaskChampion copies `depends` like any other key.
        assert_eq!(s.get("depends").map(String::as_str), Some("u"));
        assert_eq!(s["status"], "iterative");
        assert_eq!(s["iter_count"], "2");
        assert_eq!(s["iter"], "daily");
        assert_eq!(s["iter_type"], "fixed");
    }

    #[test]
    fn successor_keeps_the_star_as_taskwarrior_left_it() {
        let starred = |pairs: &[(&str, &str)]| {
            let mut all = vec![
                ("status", "iterative"),
                ("description", "x"),
                ("due", "1000000"),
                ("iter", "daily"),
                ("iter_type", "fixed"),
            ];
            all.extend_from_slice(pairs);
            let r = complete_iterative(&m(&all), Uuid::new_v4(), at(0), UTC).unwrap();
            let (id, s) = r.successor.unwrap();
            match crate::record::parse_record(id, &s, UTC) {
                crate::record::Record::Task(t) => t.starred_at,
                other => panic!("expected task, got {other:?}"),
            }
        };
        // Starred in Velvet: the next one is starred at the same time.
        let both = [("tag_starred", ""), ("velvet_starred_at", "500")];
        assert_eq!(starred(&both), Some(at(500)));
        // Unstarred in Taskwarrior, which leaves the time: the next one isn't.
        assert_eq!(starred(&[("velvet_starred_at", "500")]), None);
    }

    #[test]
    fn successor_shifts_all_dates_by_anchor_delta() {
        let t = 1_000 * DAY;
        let map = m(&[
            ("status", "iterative"),
            ("iter", "daily"),
            ("iter_type", "fixed"),
            ("scheduled", &t.to_string()),
            ("wait", &(t - DAY).to_string()),
            ("until", &(t + 5 * DAY).to_string()),
        ]);
        let r = complete_iterative(&map, Uuid::new_v4(), at(0), UTC).unwrap();
        let (_, s) = r.successor.unwrap();
        assert_eq!(s["scheduled"], (t + DAY).to_string());
        assert_eq!(s["wait"], t.to_string());
        assert_eq!(s["until"], (t + 6 * DAY).to_string());
        assert!(!s.contains_key("due"));
    }

    fn local(tz: chrono_tz::Tz, y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> String {
        tz.with_ymd_and_hms(y, mo, d, h, mi, s)
            .unwrap()
            .timestamp()
            .to_string()
    }

    fn daily_on(tz: chrono_tz::Tz, extra: &[(&str, &str)]) -> HashMap<String, String> {
        let mut map = m(&[
            ("status", "iterative"),
            ("iter", "FREQ=DAILY;INTERVAL=1"),
            ("iter_type", "fixed+"),
            ("iter_count", "1"),
        ]);
        let sched = local(tz, 2099, 1, 5, 0, 0, 0);
        map.insert("scheduled".into(), sched);
        map.insert("velvet_allday".into(), "2099-01-05".into());
        for (k, v) in extra {
            map.insert(k.to_string(), v.to_string());
        }
        map
    }

    fn successor_in(map: &HashMap<String, String>, tz: chrono_tz::Tz) -> HashMap<String, String> {
        let now = tz
            .with_ymd_and_hms(2099, 1, 5, 9, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        complete_iterative(map, Uuid::new_v4(), now, tz)
            .unwrap()
            .successor
            .unwrap()
            .1
    }

    #[test]
    fn day_keys_move_with_the_dates_in_auckland() {
        let tz = chrono_tz::Pacific::Auckland;
        let s = successor_in(&daily_on(tz, &[]), tz);
        assert_eq!(s["scheduled"], local(tz, 2099, 1, 6, 0, 0, 0));
        assert_eq!(s["velvet_allday"], "2099-01-06");
        assert_eq!(
            decode_when(Some(&s["scheduled"]), Some(&s["velvet_allday"]), tz),
            Some(When::AllDay(NaiveDate::from_ymd_opt(2099, 1, 6).unwrap()))
        );
    }

    #[test]
    fn day_keys_move_with_the_dates_in_new_york() {
        let tz = chrono_tz::America::New_York;
        let due = local(tz, 2099, 1, 9, 23, 59, 59);
        let s = successor_in(
            &daily_on(tz, &[("due", &due), ("velvet_deadline", "2099-01-09")]),
            tz,
        );
        // Anchored on `due`: both dates move a day, and so do both keys.
        assert_eq!(s["velvet_allday"], "2099-01-06");
        assert_eq!(s["velvet_deadline"], "2099-01-10");
        assert_eq!(s["due"], local(tz, 2099, 1, 10, 23, 59, 59));
    }

    #[test]
    fn a_day_written_in_another_zone_moves_by_its_own_day() {
        // Written as a Tokyo date, completed in New York: the key stays the
        // day it named, a day on.
        let map = daily_on(chrono_tz::Asia::Tokyo, &[]);
        let s = successor_in(&map, chrono_tz::America::New_York);
        assert_eq!(s["velvet_allday"], "2099-01-06");
    }

    #[test]
    fn a_key_that_no_longer_agrees_is_copied_as_is() {
        let tz = chrono_tz::America::New_York;
        let mut map = daily_on(tz, &[]);
        map.insert("scheduled".into(), local(tz, 2099, 1, 5, 9, 30, 0));
        map.insert("velvet_allday".into(), "2099-03-01".into());
        let s = successor_in(&map, tz);
        assert_eq!(s["velvet_allday"], "2099-03-01");
    }

    #[test]
    fn successor_id_matches_taskchampion() {
        let u = Uuid::new_v4();
        assert_eq!(
            successor_id(u),
            Uuid::new_v5(
                &Uuid::from_u128(0x6ab813ab_3ff5_56f4_820e_31ada24844af),
                u.as_bytes()
            )
        );
    }

    #[test]
    fn completed_task_changes() {
        let map = m(&[("iter", "daily"), ("iter_type", "fixed"), ("due", "86400")]);
        let r = complete_iterative(&map, Uuid::new_v4(), at(5), UTC).unwrap();
        assert_eq!(
            r.completed,
            vec![
                ("status".to_string(), Some("completed".to_string())),
                ("end".to_string(), Some("5".to_string())),
                ("iter".to_string(), None),
                ("iter_type".to_string(), None),
            ]
        );
    }

    #[test]
    fn series_end_gives_no_successor() {
        let map = m(&[
            ("iter", "FREQ=DAILY;COUNT=2"),
            ("iter_type", "fixed"),
            ("iter_count", "2"),
            ("due", "86400"),
        ]);
        let r = complete_iterative(&map, Uuid::new_v4(), at(0), UTC).unwrap();
        assert!(r.successor.is_none());
        // The completed task still loses iter and iter_type.
        assert_eq!(r.completed.len(), 4);
    }

    #[test]
    fn errors_without_iter_type_iter_or_anchor() {
        let u = Uuid::new_v4();
        let ok = [("iter", "daily"), ("iter_type", "fixed"), ("due", "86400")];
        for drop in ["iter", "iter_type", "due"] {
            let pairs: Vec<_> = ok.iter().filter(|(k, _)| *k != drop).copied().collect();
            assert!(
                complete_iterative(&m(&pairs), u, at(0), UTC).is_err(),
                "{drop}"
            );
        }
        let mut bad = m(&ok);
        bad.insert("iter_count".into(), "x".into());
        assert!(complete_iterative(&bad, u, at(0), UTC).is_err());
    }
}
