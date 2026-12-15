//! The successor of a completed repeating task, built as TaskChampion builds it.
//!
//! Ported from TaskChampion 3.2.0 (https://github.com/GothenburgBitFactory/taskchampion,
//! MIT license, (c) Dustin J. Mitchell and contributors): `Task::spawn_successor`
//! and the tail of `Task::set_iterative_completed` in `src/task/task.rs`. The
//! successor's id, the keys it copies and drops, and the dates it shifts are
//! the same; `tests/iter_parity.rs` compares the two maps key for key.

use crate::error::{Result, VelvetError as Error};
use crate::iter::{IterType, next_anchor, shift_date};
use crate::keys::ITERATIVE_NAMESPACE;
use chrono::{DateTime, TimeZone, Utc};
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
