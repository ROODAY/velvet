//! The reminder policy: which reminders to show now, which to arm a timer for,
//! and which shown-keys to forget. The web (and later native) clients only
//! carry out the plan.

use crate::Reminder;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::HashMap;

/// A reminder this much past its time (or less) still fires, marked late if
/// it is [`LATE_AFTER`] late; older ones are dropped.
pub const LATE_WINDOW: Duration = Duration::hours(1);
/// A reminder this far past its time is announced as late (smaller gaps are
/// timer delay, e.g. a throttled background tab).
pub const LATE_AFTER: Duration = Duration::minutes(5);
/// Shown keys are forgotten once their fire time is this old.
pub const SHOWN_KEEP: Duration = Duration::hours(48);

/// What identifies one showing of a reminder: the task and its fire time (a
/// rescheduled task fires again). The string is the task id followed by
/// `fire_at` as serialized (RFC 3339), and must stay stable: clients persist it.
pub fn reminder_key(r: &Reminder) -> String {
    let fire_at = serde_json::to_value(r.fire_at)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| r.fire_at.to_rfc3339());
    format!("{}{}", r.task.0.hyphenated(), fire_at)
}

/// A reminder to show now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct FireNow {
    pub reminder: Reminder,
    /// Its key, to record as shown.
    pub key: String,
    /// Announce it as late.
    pub late: bool,
}

/// A reminder to arm a timer for.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct Timer {
    pub reminder: Reminder,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub in_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ReminderPlan {
    pub fire_now: Vec<FireNow>,
    pub timers: Vec<Timer>,
}

/// Splits `list` (any window) into those to show now (due, less than
/// [`LATE_WINDOW`] late) and those to arm a timer for. Reminders whose key is
/// in `shown` are skipped; older ones are dropped.
pub fn plan(list: &[Reminder], now: DateTime<Utc>, shown: &HashMap<String, i64>) -> ReminderPlan {
    let mut out = ReminderPlan::default();
    let now_ms = now.timestamp_millis();
    for r in list {
        let key = reminder_key(r);
        if shown.contains_key(&key) {
            continue;
        }
        let at = r.fire_at.timestamp_millis();
        if at > now_ms {
            out.timers.push(Timer {
                reminder: r.clone(),
                in_ms: at - now_ms,
            });
        } else if now_ms - at < LATE_WINDOW.num_milliseconds() {
            out.fire_now.push(FireNow {
                reminder: r.clone(),
                key,
                late: now_ms - at >= LATE_AFTER.num_milliseconds(),
            });
        }
    }
    out
}

/// Drops entries (key to fire time in ms) whose fire time is older than [`SHOWN_KEEP`].
pub fn prune_shown(shown: HashMap<String, i64>, now: DateTime<Utc>) -> HashMap<String, i64> {
    let now_ms = now.timestamp_millis();
    let keep = SHOWN_KEEP.num_milliseconds();
    shown
        .into_iter()
        .filter(|(_, fired)| now_ms.saturating_sub(*fired) <= keep)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskId;
    use chrono::TimeZone;
    use uuid::Uuid;

    const MIN: i64 = 60_000;
    const H: i64 = 3_600_000;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, 0).unwrap()
    }
    fn at(task: u128, offset_ms: i64) -> Reminder {
        Reminder {
            task: TaskId(Uuid::from_u128(task)),
            title: format!("t{task}"),
            fire_at: now() + Duration::milliseconds(offset_ms),
            all_day: false,
            nag: None,
        }
    }
    fn none() -> HashMap<String, i64> {
        HashMap::new()
    }

    #[test]
    fn future_reminders_become_timers() {
        let r = at(1, 10 * MIN);
        let p = plan(std::slice::from_ref(&r), now(), &none());
        assert!(p.fire_now.is_empty());
        assert_eq!(
            p.timers,
            vec![Timer {
                reminder: r,
                in_ms: 10 * MIN
            }]
        );
    }

    #[test]
    fn fires_a_reminder_30_minutes_late_now_marked_late() {
        let r = at(1, -30 * MIN);
        let p = plan(std::slice::from_ref(&r), now(), &none());
        assert!(p.timers.is_empty());
        assert_eq!(p.fire_now.len(), 1);
        assert_eq!(p.fire_now[0].reminder, r);
        assert!(p.fire_now[0].late);
        assert_eq!(p.fire_now[0].key, reminder_key(&r));
    }

    #[test]
    fn drops_a_reminder_2_hours_late() {
        let p = plan(&[at(1, -120 * MIN)], now(), &none());
        assert_eq!(p, ReminderPlan::default());
    }

    #[test]
    fn window_edge_is_exclusive_at_an_hour() {
        assert_eq!(plan(&[at(1, -H + 1)], now(), &none()).fire_now.len(), 1);
        assert!(plan(&[at(1, -H)], now(), &none()).fire_now.is_empty());
    }

    #[test]
    fn skips_a_reminder_already_shown_past_or_future() {
        let past = at(1, -5 * MIN);
        let future = at(2, 5 * MIN);
        let shown = HashMap::from([
            (reminder_key(&past), past.fire_at.timestamp_millis()),
            (reminder_key(&future), future.fire_at.timestamp_millis()),
        ]);
        let p = plan(&[past, future], now(), &shown);
        assert_eq!(p, ReminderPlan::default());
    }

    #[test]
    fn fires_one_due_exactly_now_not_late() {
        let r = at(1, 0);
        let p = plan(std::slice::from_ref(&r), now(), &none());
        assert_eq!(p.fire_now.len(), 1);
        assert_eq!(p.fire_now[0].reminder, r);
        assert!(!p.fire_now[0].late);
    }

    #[test]
    fn late_from_5_minutes_on_not_before() {
        let late = |off| plan(&[at(1, off)], now(), &none()).fire_now[0].late;
        assert!(!late(-5 * MIN + 1));
        assert!(late(-5 * MIN));
        assert!(!late(0));
    }

    #[test]
    fn prunes_entries_older_than_48_hours() {
        let n = now().timestamp_millis();
        let shown = HashMap::from([
            ("old".to_string(), n - 49 * H),
            ("edge".to_string(), n - 48 * H),
            ("fresh".to_string(), n - H),
            ("future".to_string(), n + H),
        ]);
        let kept = prune_shown(shown, now());
        let mut keys: Vec<_> = kept.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, vec!["edge", "fresh", "future"]);
        assert_eq!(kept["edge"], n - 48 * H);
    }

    #[test]
    fn a_rescheduled_task_notifies_again_at_its_new_time() {
        let before = at(1, -10 * MIN);
        let after = at(1, 20 * MIN);
        let shown = HashMap::from([(reminder_key(&before), before.fire_at.timestamp_millis())]);
        let p = plan(std::slice::from_ref(&after), now(), &shown);
        assert_eq!(
            p.timers,
            vec![Timer {
                reminder: after,
                in_ms: 20 * MIN
            }]
        );
    }

    #[test]
    fn key_is_task_id_then_fire_at_as_serialized() {
        // Pinned: clients persist these strings (web: localStorage `velvet.shown`).
        let r = Reminder {
            task: TaskId(Uuid::from_u128(0x1234)),
            title: "x".into(),
            fire_at: Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, 0).unwrap(),
            all_day: false,
            nag: None,
        };
        assert_eq!(
            reminder_key(&r),
            "00000000-0000-0000-0000-0000000012342026-12-03T12:00:00Z"
        );
        // and matches the JSON the clients see
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(
            reminder_key(&r),
            format!(
                "{}{}",
                j["task"].as_str().unwrap(),
                j["fire_at"].as_str().unwrap()
            )
        );
    }
}
