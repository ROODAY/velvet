//! The agenda: every open task with a date or a deadline, from every list,
//! grouped by day. Pure, like the other views.

use crate::current;
use crate::index::Index;
use crate::model::*;
use crate::views;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;

/// What puts a row on its day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum AgendaKind {
    /// The task's date (`when`); its deadline, if any, is on `task` for a chip.
    Date,
    /// The task's deadline, on a day other than its date's.
    Deadline,
}

/// One task on one day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct AgendaRow {
    pub kind: AgendaKind,
    /// The local day the row is on (rows under Past keep their own day).
    pub day: NaiveDate,
    /// The task as it shows today: a repeat's current occurrence.
    pub task: TaskItem,
    /// The task's list, as `lists` names it.
    pub list: ListKey,
    pub list_name: String,
    /// A subtask's parent, when the list shows it under one.
    pub parent_title: Option<String>,
    /// The task has subtasks (open or completed, in any list), so it can't
    /// repeat.
    pub has_subtasks: bool,
    /// Its open subtasks (waiting ones and those in other lists too):
    /// completing the task completes these with it.
    pub open_subtasks: u32,
}

/// A group of rows: Past, Today, Tomorrow or a later day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct AgendaDay {
    pub heading: Heading,
    pub rows: Vec<AgendaRow>,
}

/// Past (if anything has passed), then Today (always, even empty), then each
/// later day that has rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct AgendaView {
    pub days: Vec<AgendaDay>,
}

/// A row before it is sorted: `task` indexes the shown records.
struct Placed {
    kind: AgendaKind,
    day: NaiveDate,
    /// The time of a timed date row; `None` for all-day and deadline rows.
    time: Option<DateTime<Utc>>,
    list: usize,
    task: usize,
}

/// The agenda on the day `today` at `now`. It has no end: every future date
/// is in it.
///
/// A task with a date is on its local day (a timed one stays there after its
/// time passes, `overdue`, as in lists); one with a deadline on another day
/// is there too, as a deadline row. Within a day all-day and deadline rows
/// come first, then timed ones by time; ties go by list order, then My
/// order. Past holds every earlier day's rows, oldest first.
pub fn agenda(index: &Index, today: NaiveDate, now: DateTime<Utc>) -> AgendaView {
    let tz = index.tz;
    let mt = views::my_tasks_norm(index);
    let lists = views::list_entries(index);
    let list_of: HashMap<&Option<String>, usize> =
        lists.iter().enumerate().map(|(i, l)| (&l.0, i)).collect();

    let mut shown: Vec<Cow<TaskRecord>> = Vec::new();
    let mut placed: Vec<Placed> = Vec::new();
    for t in index.tasks.values() {
        // A repeat moves its date and deadline together, so a task without
        // either never gets one.
        if t.status != TaskStatus::Open
            || (t.when.is_none() && t.deadline.is_none())
            || views::hidden(index, t, today, now)
        {
            continue;
        }
        // Every open task's list is among `lists` (projects without a record
        // are listed too); the fallback only keeps this total.
        let list = list_of
            .get(&views::norm_with(&mt, &t.list))
            .copied()
            .unwrap_or(0);
        let t = current::shown(t, today, tz);
        let task = shown.len();
        let date_day = t.when.as_ref().map(|w| views::when_date(w, tz));
        if let Some(day) = date_day {
            let time = match t.when {
                Some(When::At(at)) => Some(at),
                _ => None,
            };
            placed.push(Placed {
                kind: AgendaKind::Date,
                day,
                time,
                list,
                task,
            });
        }
        if let Some(day) = t.deadline.filter(|d| Some(*d) != date_day) {
            placed.push(Placed {
                kind: AgendaKind::Deadline,
                day,
                time: None,
                list,
                task,
            });
        }
        shown.push(t);
    }

    // `None < Some`: all-day rows before timed ones.
    placed.sort_by(|a, b| {
        (a.day, a.time, a.list)
            .cmp(&(b.day, b.time, b.list))
            .then_with(|| views::my_order(&shown[a.task], &shown[b.task]))
    });

    let subtasks = views::subtask_counts(index);
    let row = |p: Placed| {
        let t = &shown[p.task];
        let (_, key, name) = &lists[p.list];
        AgendaRow {
            kind: p.kind,
            day: p.day,
            task: views::item(index, t, today, now),
            list: key.clone(),
            list_name: name.clone(),
            parent_title: parent(index, &mt, t).map(|p| p.title.clone()),
            has_subtasks: subtasks.contains_key(&t.id),
            open_subtasks: subtasks.get(&t.id).copied().unwrap_or(0),
        }
    };
    let mut days: Vec<AgendaDay> = Vec::new();
    let mut placed = placed.into_iter().peekable();
    let past: Vec<AgendaRow> = std::iter::from_fn(|| placed.next_if(|p| p.day < today))
        .map(&row)
        .collect();
    if !past.is_empty() {
        days.push(AgendaDay {
            heading: Heading::Past,
            rows: past,
        });
    }
    days.push(AgendaDay {
        heading: Heading::Today,
        rows: Vec::new(),
    });
    for p in placed {
        let heading = views::group_heading(Some(p.day), today, Heading::NoDate);
        match days.last_mut() {
            Some(g) if g.heading == heading => g.rows.push(row(p)),
            _ => days.push(AgendaDay {
                heading,
                rows: vec![row(p)],
            }),
        }
    }
    AgendaView { days }
}

/// The parent a list shows `t` under: open, top-level and in the same list.
fn parent<'a>(index: &'a Index, mt: &str, t: &TaskRecord) -> Option<&'a TaskRecord> {
    let p = index.tasks.get(&t.parent?)?;
    (p.status == TaskStatus::Open
        && p.parent.is_none()
        && views::norm_with(mt, &p.list) == views::norm_with(mt, &t.list))
    .then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Record;
    use chrono::{NaiveDateTime, TimeZone};
    use chrono_tz::{America::Los_Angeles, Tz};
    use uuid::Uuid;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    /// A UTC instant, `YYYY-MM-DD HH:MM`.
    fn utc(s: &str) -> DateTime<Utc> {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
            .unwrap()
            .and_utc()
    }
    /// A wall time in Los Angeles; `later` picks the second of an ambiguous one.
    fn la(s: &str, later: bool) -> DateTime<Utc> {
        let naive = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        let r = Los_Angeles.from_local_datetime(&naive);
        let t = if later { r.latest() } else { r.earliest() };
        t.unwrap().to_utc()
    }
    fn task(n: u128, title: &str) -> TaskRecord {
        TaskRecord {
            id: TaskId(Uuid::from_u128(n)),
            title: title.into(),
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
        }
    }
    fn on(n: u128, title: &str, day: &str) -> TaskRecord {
        TaskRecord {
            when: Some(When::AllDay(d(day))),
            ..task(n, title)
        }
    }
    fn at(n: u128, title: &str, t: DateTime<Utc>) -> TaskRecord {
        TaskRecord {
            when: Some(When::At(t)),
            ..task(n, title)
        }
    }
    fn due(n: u128, title: &str, day: &str) -> TaskRecord {
        TaskRecord {
            deadline: Some(d(day)),
            ..task(n, title)
        }
    }
    fn list(n: u128, name: &str, order: &str) -> ListRecord {
        ListRecord {
            uuid: Uuid::from_u128(n),
            name: name.into(),
            order: Some(order.into()),
            sort: SortMode::MyOrder,
            deleted: false,
        }
    }
    fn build(tasks: Vec<TaskRecord>, lists: Vec<ListRecord>, tz: Tz) -> Index {
        let mut recs: Vec<(Uuid, Record)> = tasks
            .into_iter()
            .map(|t| (t.id.0, Record::Task(t)))
            .collect();
        recs.extend(lists.into_iter().map(|l| (l.uuid, Record::List(l))));
        Index::from_records(recs, tz)
    }
    const TODAY: &str = "2026-12-21";
    fn now() -> DateTime<Utc> {
        utc("2026-12-21 12:00")
    }
    fn view(tasks: Vec<TaskRecord>) -> AgendaView {
        agenda(&build(tasks, vec![], Tz::UTC), d(TODAY), now())
    }
    /// One line per day: `Heading: title, title`, a deadline row as `!title`.
    fn shape(v: &AgendaView) -> Vec<String> {
        v.days
            .iter()
            .map(|g| {
                let rows: Vec<String> = g
                    .rows
                    .iter()
                    .map(|r| match r.kind {
                        AgendaKind::Date => r.task.title.clone(),
                        AgendaKind::Deadline => format!("!{}", r.task.title),
                    })
                    .collect();
                format!("{:?}: {}", g.heading, rows.join(", "))
                    .trim_end()
                    .to_string()
            })
            .collect()
    }
    fn rows(v: &AgendaView) -> Vec<&AgendaRow> {
        v.days.iter().flat_map(|g| &g.rows).collect()
    }

    #[test]
    fn agenda_date_only() {
        let v = view(vec![on(1, "a", "2026-12-23")]);
        assert_eq!(shape(&v), ["Today:", "On(2026-12-23): a"]);
        let r = rows(&v)[0];
        assert_eq!(r.day, d("2026-12-23"));
        assert_eq!(r.list, ListKey::MyTasks);
        assert_eq!(r.list_name, "My Tasks");
        assert_eq!(r.parent_title, None);
    }

    #[test]
    fn agenda_deadline_only() {
        let v = view(vec![due(1, "a", "2026-12-24")]);
        assert_eq!(shape(&v), ["Today:", "On(2026-12-24): !a"]);
        let r = rows(&v)[0];
        assert_eq!(r.task.when, None);
        assert_eq!(r.task.deadline, Some(d("2026-12-24")));
    }

    #[test]
    fn agenda_date_and_deadline_on_different_days_show_twice() {
        let t = TaskRecord {
            deadline: Some(d("2026-12-24")),
            ..on(1, "a", "2026-12-22")
        };
        let v = view(vec![t]);
        assert_eq!(shape(&v), ["Today:", "Tomorrow: a", "On(2026-12-24): !a"]);
        // The date row carries the deadline for its chip.
        assert_eq!(rows(&v)[0].task.deadline, Some(d("2026-12-24")));
        assert_eq!(rows(&v)[0].task.id, rows(&v)[1].task.id);
    }

    #[test]
    fn agenda_date_and_deadline_on_the_same_day_show_once() {
        let t = TaskRecord {
            deadline: Some(d("2026-12-22")),
            ..at(1, "a", utc("2026-12-22 09:00"))
        };
        let v = view(vec![t]);
        assert_eq!(shape(&v), ["Today:", "Tomorrow: a"]);
        let r = rows(&v)[0];
        assert_eq!(r.kind, AgendaKind::Date);
        assert_eq!(r.task.deadline, Some(d("2026-12-22")));
    }

    #[test]
    fn agenda_all_day_rows_come_before_timed_ones() {
        let v = view(vec![
            at(1, "t1500", utc("2026-12-22 15:00")),
            TaskRecord {
                order: Some("b".into()),
                ..on(2, "allday", "2026-12-22")
            },
            at(3, "t0800", utc("2026-12-22 08:00")),
            TaskRecord {
                order: Some("a".into()),
                ..due(4, "deadline", "2026-12-22")
            },
        ]);
        assert_eq!(
            shape(&v),
            ["Today:", "Tomorrow: !deadline, allday, t0800, t1500"]
        );
    }

    #[test]
    fn agenda_past_is_first_and_oldest_first() {
        let v = view(vec![
            on(1, "a", "2026-12-10"),
            due(2, "b", "2026-12-05"),
            at(3, "c", utc("2026-12-18 09:00")),
            on(4, "d", "2026-12-18"),
            on(5, "later", "2026-12-30"),
        ]);
        assert_eq!(
            shape(&v),
            ["Past: !b, a, d, c", "Today:", "On(2026-12-30): later"]
        );
        assert!(rows(&v)[1].task.overdue);
        assert_eq!(rows(&v)[1].day, d("2026-12-10"));
    }

    #[test]
    fn agenda_today_is_always_there() {
        assert_eq!(shape(&view(vec![])), ["Today:"]);
        // Undated, completed and deleted tasks are not in it.
        let v = view(vec![
            task(1, "undated"),
            TaskRecord {
                status: TaskStatus::Completed,
                completed_at: Some(utc("2026-12-20 10:00")),
                ..on(2, "done", "2026-12-21")
            },
            TaskRecord {
                status: TaskStatus::Deleted,
                ..on(3, "gone", "2026-12-21")
            },
        ]);
        assert_eq!(shape(&v), ["Today:"]);
    }

    #[test]
    fn agenda_shows_only_a_missed_repeats_current_occurrence() {
        let r = TaskRecord {
            iter: Some("FREQ=DAILY".into()),
            iter_type: Some("fixed+".into()),
            ..on(1, "daily", "2026-12-10")
        };
        let v = view(vec![r]);
        assert_eq!(shape(&v), ["Today: daily"]);
        assert_eq!(rows(&v)[0].task.when, Some(When::AllDay(d(TODAY))));
        assert!(!rows(&v)[0].task.overdue);
    }

    #[test]
    fn agenda_leaves_out_waiting_tasks_and_their_subtasks() {
        let waiting = TaskRecord {
            wait: Some(utc("2026-12-25 00:00")),
            ..on(1, "waiting", "2026-12-28")
        };
        let sub = TaskRecord {
            parent: Some(TaskId(Uuid::from_u128(1))),
            ..on(2, "sub", "2026-12-28")
        };
        let waited = TaskRecord {
            wait: Some(utc("2026-12-21 12:00")),
            ..on(3, "waited", "2026-12-28")
        };
        assert_eq!(
            shape(&view(vec![waiting, sub, waited])),
            ["Today:", "On(2026-12-28): waited"]
        );
    }

    #[test]
    fn agenda_subtasks_are_rows_with_their_parent() {
        let parent = TaskRecord {
            list: ListKey::Named("Work".into()),
            ..task(1, "Parent")
        };
        let sub = TaskRecord {
            list: ListKey::Named("work".into()),
            parent: Some(parent.id),
            ..on(2, "sub", "2026-12-22")
        };
        let idx = build(vec![parent, sub], vec![list(10, "Work", "a")], Tz::UTC);
        let v = agenda(&idx, d(TODAY), now());
        assert_eq!(shape(&v), ["Today:", "Tomorrow: sub"]);
        let r = rows(&v)[0];
        assert_eq!(r.parent_title.as_deref(), Some("Parent"));
        assert_eq!(r.list, ListKey::Named("Work".into()));
        assert_eq!(r.list_name, "Work");
    }

    #[test]
    fn agenda_rows_say_whether_a_task_has_subtasks_and_how_many_are_open() {
        let sub = |n: u128, title: &str, parent: u128| TaskRecord {
            parent: Some(TaskId(Uuid::from_u128(parent))),
            ..task(n, title)
        };
        let idx = build(
            vec![
                on(1, "p open", "2026-12-22"),
                sub(11, "open sub", 1),
                on(2, "p completed", "2026-12-22"),
                TaskRecord {
                    status: TaskStatus::Completed,
                    completed_at: Some(utc("2026-12-20 12:00")),
                    ..sub(12, "done sub", 2)
                },
                on(3, "p deleted", "2026-12-22"),
                TaskRecord {
                    status: TaskStatus::Deleted,
                    ..sub(13, "deleted sub", 3)
                },
                on(4, "p other list", "2026-12-22"),
                TaskRecord {
                    list: ListKey::Named("Work".into()),
                    ..sub(14, "elsewhere sub", 4)
                },
                on(5, "p waiting", "2026-12-22"),
                TaskRecord {
                    wait: Some(utc("2026-12-25 00:00")),
                    ..sub(15, "waiting sub", 5)
                },
                on(6, "p none", "2026-12-22"),
                // Two open subtasks, one of them on the agenda too.
                due(7, "p two", "2026-12-22"),
                sub(17, "sub a", 7),
                TaskRecord {
                    when: Some(When::AllDay(d("2026-12-23"))),
                    ..sub(18, "sub b", 7)
                },
            ],
            vec![list(10, "Work", "a")],
            Tz::UTC,
        );
        let v = agenda(&idx, d(TODAY), now());
        let got: HashMap<String, (bool, u32)> = rows(&v)
            .iter()
            .map(|r| (r.task.title.clone(), (r.has_subtasks, r.open_subtasks)))
            .collect();
        assert_eq!(got["p open"], (true, 1));
        assert_eq!(got["p completed"], (true, 0));
        assert_eq!(got["p deleted"], (false, 0));
        assert_eq!(got["p other list"], (true, 1));
        assert_eq!(got["p waiting"], (true, 1));
        assert_eq!(got["p none"], (false, 0));
        assert_eq!(got["p two"], (true, 2));
        assert_eq!(got["sub b"], (false, 0));
    }

    #[test]
    fn agenda_a_time_passed_today_stays_in_today_and_is_overdue() {
        let v = view(vec![
            at(1, "morning", utc("2026-12-21 09:00")),
            at(2, "evening", utc("2026-12-21 18:00")),
        ]);
        assert_eq!(shape(&v), ["Today: morning, evening"]);
        assert!(rows(&v)[0].task.overdue);
        assert!(!rows(&v)[1].task.overdue);
    }

    #[test]
    fn agenda_ties_follow_list_order_then_my_order() {
        let in_list = |n, title, l: &str, order: &str| TaskRecord {
            list: ListKey::Named(l.into()),
            order: Some(order.into()),
            ..on(n, title, "2026-12-22")
        };
        let idx = build(
            vec![
                in_list(1, "h1", "Home", "a"),
                in_list(2, "w2", "Work", "b"),
                in_list(3, "w1", "Work", "a"),
                on(4, "m1", "2026-12-22"),
            ],
            vec![list(10, "Home", "b"), list(11, "Work", "a")],
            Tz::UTC,
        );
        let v = agenda(&idx, d(TODAY), now());
        assert_eq!(shape(&v), ["Today:", "Tomorrow: m1, w1, w2, h1"]);
        assert_eq!(rows(&v)[3].list_name, "Home");
    }

    #[test]
    fn agenda_follows_the_day() {
        let idx = build(
            vec![on(1, "a", "2026-12-22"), due(2, "b", "2026-12-21")],
            vec![],
            Tz::UTC,
        );
        let v = agenda(&idx, d(TODAY), now());
        assert_eq!(shape(&v), ["Today: !b", "Tomorrow: a"]);
        let v = agenda(&idx, d("2026-12-22"), utc("2026-12-22 12:00"));
        assert_eq!(shape(&v), ["Past: !b", "Today: a"]);
    }

    #[test]
    fn agenda_days_are_local() {
        let idx = build(
            vec![
                // 22:30 on the 21st in Los Angeles.
                at(1, "late", utc("2026-12-22 06:30")),
                // 00:30 on the 22nd.
                at(2, "early", utc("2026-12-22 08:30")),
            ],
            vec![],
            Los_Angeles,
        );
        let v = agenda(&idx, d(TODAY), utc("2026-12-21 20:00"));
        assert_eq!(shape(&v), ["Today: late", "Tomorrow: early"]);
    }

    #[test]
    fn agenda_across_the_spring_clock_change() {
        let idx = build(
            vec![
                at(1, "0330", la("2026-03-08 03:30", false)),
                at(2, "0130", la("2026-03-08 01:30", false)),
                on(3, "allday", "2026-03-08"),
                at(4, "2330", la("2026-03-08 23:30", false)),
            ],
            vec![],
            Los_Angeles,
        );
        let v = agenda(&idx, d("2026-03-07"), la("2026-03-07 12:00", false));
        assert_eq!(shape(&v), ["Today:", "Tomorrow: allday, 0130, 0330, 2330"]);
    }

    #[test]
    fn agenda_across_the_autumn_clock_change() {
        let idx = build(
            vec![
                // 01:30 the first time (PDT), then 01:10 the second time (PST).
                at(1, "first0130", la("2026-11-01 01:30", false)),
                at(2, "second0110", la("2026-11-01 01:10", true)),
                at(3, "0030", la("2026-11-01 00:30", false)),
                // Daily at 09:00, missed since before the change: today at
                // 09:00 PST.
                TaskRecord {
                    iter: Some("FREQ=DAILY".into()),
                    iter_type: Some("fixed+".into()),
                    ..at(4, "daily", la("2026-10-30 09:00", false))
                },
            ],
            vec![],
            Los_Angeles,
        );
        let v = agenda(&idx, d("2026-10-31"), la("2026-10-31 12:00", false));
        assert_eq!(
            shape(&v),
            ["Today: daily", "Tomorrow: 0030, first0130, second0110"]
        );
        let v = agenda(&idx, d("2026-11-02"), la("2026-11-02 04:00", false));
        assert_eq!(
            shape(&v),
            ["Past: 0030, first0130, second0110", "Today: daily"]
        );
        let daily = &v.days[1].rows[0].task;
        assert_eq!(daily.when, Some(When::At(utc("2026-11-02 17:00"))));
    }
}
