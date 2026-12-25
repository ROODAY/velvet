//! View models derived from the index. Pure.

use crate::current;
use crate::error::{Result, VelvetError};
use crate::index::Index;
use crate::model::*;
use crate::search::fold;
use crate::successor::successor_id;
use crate::tags::alphabetical;
use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashMap;

/// Normalised list identity: `None` is My Tasks (also empty/blank projects).
type Norm = Option<String>;

/// A list name equal (normalised) to the current My Tasks display name is
/// My Tasks itself, so a synced record or project spelled that way cannot
/// shadow or duplicate it.
/// The normalised identity of `k`, given the My Tasks norm (computed once by
/// the caller with [`my_tasks_norm`]).
pub(crate) fn norm_with(my_tasks: &str, k: &ListKey) -> Norm {
    match k {
        ListKey::MyTasks => None,
        ListKey::Named(n) => norm_name(n).filter(|n| n != my_tasks),
    }
}

pub(crate) fn my_tasks_norm(index: &Index) -> String {
    let name = index.meta.my_tasks_name.as_deref().unwrap_or("My Tasks");
    norm_name(name).unwrap_or_else(|| "my tasks".to_string())
}

fn norm_name(n: &str) -> Norm {
    let t = n.trim();
    (!t.is_empty()).then(|| t.to_lowercase())
}

pub(crate) struct Entry {
    pub(crate) norm: Norm,
    key: ListKey,
    name: String,
    order: Option<String>,
    pub(crate) sort: SortMode,
}

/// Every list, in the lists' order.
pub(crate) fn entries(index: &Index) -> Vec<Entry> {
    let mt = my_tasks_norm(index);
    let mut by_norm: HashMap<Norm, Entry> = HashMap::new();
    by_norm.insert(
        None,
        Entry {
            norm: None,
            key: ListKey::MyTasks,
            name: index
                .meta
                .my_tasks_name
                .clone()
                .unwrap_or_else(|| "My Tasks".to_string()),
            order: index.meta.my_tasks_order.clone(),
            sort: index.meta.my_tasks_sort,
        },
    );
    // Records: lowest uuid wins.
    let mut recs: Vec<&ListRecord> = index.lists.values().filter(|l| !l.deleted).collect();
    recs.sort_by_key(|l| l.uuid);
    for l in recs {
        let Some(norm) = norm_with(&mt, &ListKey::Named(l.name.clone())) else {
            continue;
        };
        by_norm.entry(Some(norm.clone())).or_insert_with(|| Entry {
            norm: Some(norm),
            key: ListKey::Named(l.name.trim().to_string()),
            name: l.name.trim().to_string(),
            order: l.order.clone(),
            sort: l.sort,
        });
    }
    // Projects in use without a record: most common spelling, ties lexicographic.
    let mut spellings: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for t in index.tasks.values() {
        if t.status == TaskStatus::Deleted {
            continue;
        }
        if let ListKey::Named(n) = &t.list
            && let Some(norm) = norm_with(&mt, &t.list)
            && !by_norm.contains_key(&Some(norm.clone()))
        {
            *spellings
                .entry(norm)
                .or_default()
                .entry(n.trim().to_string())
                .or_default() += 1;
        }
    }
    for (norm, counts) in spellings {
        let name = counts
            .into_iter()
            .min_by(|(a, ca), (b, cb)| cb.cmp(ca).then_with(|| a.cmp(b)))
            .map(|(n, _)| n)
            .unwrap_or_default();
        by_norm.insert(
            Some(norm.clone()),
            Entry {
                norm: Some(norm),
                key: ListKey::Named(name.clone()),
                name,
                order: None,
                sort: SortMode::MyOrder,
            },
        );
    }
    let mut v: Vec<Entry> = by_norm.into_values().collect();
    v.sort_by(|a, b| {
        // Unordered My Tasks sorts first; other unordered lists go after ordered ones.
        let rank = |e: &Entry| match (&e.order, e.norm.is_none()) {
            (None, true) => 0,
            (Some(_), _) => 1,
            (None, false) => 2,
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.order.cmp(&b.order))
            .then_with(|| alphabetical(&a.name, &b.name))
    });
    v
}

/// The named lists of `index` as `(normalised name, order)`, as `entries`
/// collapses them (My Tasks excluded, deleted records excluded, names used
/// only by tasks included).
pub(crate) fn named_entries(index: &Index) -> Vec<(String, Option<String>)> {
    entries(index)
        .into_iter()
        .filter_map(|e| e.norm.map(|n| (n, e.order)))
        .collect()
}

/// Every list as `(normalised name, key, display name)`, in list order.
pub(crate) fn list_entries(index: &Index) -> Vec<(Norm, ListKey, String)> {
    entries(index)
        .into_iter()
        .map(|e| (e.norm, e.key, e.name))
        .collect()
}

/// The local calendar day of a task's date, in `tz`.
pub(crate) fn when_date(when: &When, tz: Tz) -> NaiveDate {
    match when {
        When::AllDay(d) => *d,
        When::At(t) => t.with_timezone(&tz).date_naive(),
    }
}

/// An open task kept out of the lists: one still waiting (`wait` after `now`;
/// equal counts as passed), or one its series has moved past.
pub(crate) fn hidden(index: &Index, t: &TaskRecord, today: NaiveDate, now: DateTime<Utc>) -> bool {
    let waiting = |t: &TaskRecord| {
        t.status == TaskStatus::Open
            && t.wait.is_some()
            && current::shown(t, today, index.tz)
                .wait
                .is_some_and(|w| w > now)
    };
    waiting(t)
        || superseded(index, t)
        // A subtask goes with its parent: the whole family waits together.
        || t.parent
            .and_then(|p| index.tasks.get(&p))
            .is_some_and(waiting)
}

/// Every later instance of the series of `id` that is stored, in order.
pub(crate) fn later_instances(index: &Index, id: TaskId) -> impl Iterator<Item = &TaskRecord> {
    let next = |t: TaskId| index.task(TaskId(successor_id(t.0)));
    std::iter::successors(next(id), move |t| next(t.id))
}

/// Whether `t` is open and has a next occurrence.
pub(crate) fn repeats(t: &TaskRecord) -> bool {
    t.status == TaskStatus::Open && t.iter.is_some()
}

/// An open instance the series has moved past: one device un-completed it while
/// another completed later ones. Only the last one counts. A task un-completed
/// as a one-off (it no longer repeats) is not part of the series.
pub(crate) fn superseded(index: &Index, t: &TaskRecord) -> bool {
    repeats(t) && later_instances(index, t.id).any(|l| l.status != TaskStatus::Deleted)
}

/// The tasks with subtasks, and how many of each one's are open. Counted as
/// the store does: a task with any subtask not deleted (open or completed, in
/// any list) can't repeat, and completing it completes every open one
/// (waiting ones and those in other lists too).
pub(crate) fn subtask_counts(index: &Index) -> HashMap<TaskId, u32> {
    let mut counts: HashMap<TaskId, u32> = HashMap::new();
    for t in index.tasks.values() {
        if let Some(p) = t.parent
            && t.status != TaskStatus::Deleted
        {
            *counts.entry(p).or_default() += u32::from(t.status == TaskStatus::Open);
        }
    }
    counts
}

pub(crate) fn summarize(e: &Entry, open_count: usize) -> ListSummary {
    ListSummary {
        key: e.key.clone(),
        name: e.name.clone(),
        sort: e.sort,
        open_count,
    }
}

/// One pass over the tasks counts the visible open ones per list; the cost is
/// linear in tasks plus lists.
pub fn lists(index: &Index, today: NaiveDate, now: DateTime<Utc>) -> Vec<ListSummary> {
    let mt = my_tasks_norm(index);
    let mut counts: HashMap<Norm, usize> = HashMap::new();
    for t in index.tasks.values() {
        if t.status == TaskStatus::Open && !hidden(index, t, today, now) {
            *counts.entry(norm_with(&mt, &t.list)).or_default() += 1;
        }
    }
    entries(index)
        .iter()
        .map(|e| summarize(e, counts.get(&e.norm).copied().unwrap_or(0)))
        .collect()
}

/// Every tag on an open or completed task, in alphabetical order.
pub fn tags(index: &Index) -> Vec<TagSummary> {
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for t in index.tasks.values() {
        if t.status == TaskStatus::Deleted {
            continue;
        }
        for tag in &t.tags {
            let (open, total) = counts.entry(tag).or_default();
            *open += usize::from(t.status == TaskStatus::Open);
            *total += 1;
        }
    }
    let mut v: Vec<TagSummary> = counts
        .into_iter()
        .map(|(name, (open_count, total_count))| TagSummary {
            name: name.to_string(),
            open_count,
            total_count,
        })
        .collect();
    v.sort_by(|a, b| alphabetical(&a.name, &b.name));
    v
}

/// The priorities of the user's own (any but High, Medium and Low) on open and
/// completed tasks, in alphabetical order.
pub fn own_priorities(index: &Index) -> Vec<String> {
    let mut v: Vec<String> = index
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted)
        .filter_map(|t| t.priority.clone())
        .filter(|p| !matches!(p.as_str(), "H" | "M" | "L"))
        .collect();
    v.sort_by(|a, b| alphabetical(a, b));
    v.dedup();
    v
}

/// The date of a completed repeating task's successor while that is open and
/// still repeating. A completed task has no `iter` any more, so the successor's
/// id (derived from the task's) is looked up for every completed task.
fn next_of(index: &Index, t: &TaskRecord, today: NaiveDate) -> Option<When> {
    if t.status != TaskStatus::Completed {
        return None;
    }
    let s = index.tasks.get(&TaskId(successor_id(t.id.0)))?;
    (s.status == TaskStatus::Open && s.iter.is_some())
        .then(|| current::shown(s, today, index.tz).when.clone())
        .flatten()
}

fn overdue(t: &TaskRecord, today: NaiveDate, now: DateTime<Utc>) -> bool {
    t.status == TaskStatus::Open
        && match t.when {
            Some(When::At(at)) => at <= now,
            Some(When::AllDay(day)) => day < today,
            None => false,
        }
}

/// The next instant after `now` at which the views change with no edit and
/// within the same day: a task's time passes, or a waiting task shows. A new
/// day changes them too; that is for the caller to watch.
pub fn next_change(index: &Index, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let today = now.with_timezone(&index.tz).date_naive();
    index
        .tasks
        .values()
        .filter(|t| t.status == TaskStatus::Open && !superseded(index, t))
        .flat_map(|t| {
            let t = current::shown(t, today, index.tz);
            let time = match t.when {
                Some(When::At(at)) => Some(at),
                _ => None,
            };
            [time, t.wait]
        })
        .flatten()
        .filter(|at| *at > now)
        .min()
}

/// `t` is the task as it shows today (`current::shown`).
pub(crate) fn item(
    index: &Index,
    t: &TaskRecord,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> TaskItem {
    TaskItem {
        id: t.id,
        title: t.title.clone(),
        details: t.details.clone(),
        list: t.list.clone(),
        parent: t.parent,
        when: t.when.clone(),
        overdue: overdue(t, today, now),
        deadline: t.deadline,
        starred: t.starred_at.is_some(),
        completed: t.status == TaskStatus::Completed,
        completed_at: t.completed_at,
        repeat: t.repeat.clone(),
        repeat_text: match (&t.repeat, &t.iter) {
            (None, Some(text)) if t.status == TaskStatus::Open && !text.is_empty() => {
                Some(text.clone())
            }
            _ => None,
        },
        next: next_of(index, t, today),
        nag: t.when.as_ref().and(t.nag),
        priority: t.priority.clone(),
        tags: t.tags.clone(),
        created: t.entry,
    }
}

pub(crate) fn my_order(a: &TaskRecord, b: &TaskRecord) -> Ordering {
    match (&a.order, &b.order) {
        (Some(x), Some(y)) => x.cmp(y).then_with(|| a.id.0.cmp(&b.id.0)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => b.entry.cmp(&a.entry).then_with(|| a.id.0.cmp(&b.id.0)),
    }
}

fn when_instant(d: &When, tz: Tz) -> DateTime<Utc> {
    match d {
        When::At(t) => *t,
        When::AllDay(date) => local_instant(*date, NaiveTime::MIN, tz)
            .unwrap_or_else(|| date.and_time(NaiveTime::MIN).and_utc()),
    }
}

pub(crate) fn local_instant(date: NaiveDate, time: NaiveTime, tz: Tz) -> Option<DateTime<Utc>> {
    let naive = date.and_time(time);
    tz.from_local_datetime(&naive)
        .earliest()
        // Inside a DST gap: use the same wall time an hour later.
        .or_else(|| {
            tz.from_local_datetime(&(naive + Duration::hours(1)))
                .earliest()
        })
        .map(|t| t.with_timezone(&Utc))
}

pub fn list_view(
    index: &Index,
    key: &ListKey,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Result<ListView> {
    let mt = my_tasks_norm(index);
    let norm = norm_with(&mt, key);
    let entry = entries(index)
        .into_iter()
        .find(|e| e.norm == norm)
        .ok_or_else(|| {
            VelvetError::NotFound(match key {
                ListKey::MyTasks => "My Tasks".to_string(),
                ListKey::Named(n) => n.clone(),
            })
        })?;
    let subtasks = subtask_counts(index);
    Ok(entry_view(index, &entry, &mt, &subtasks, today, now))
}

/// One view per given list, in synced list order; unknown keys are skipped.
pub fn all_tasks(
    index: &Index,
    lists: &[ListKey],
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Vec<ListView> {
    let mt = my_tasks_norm(index);
    let wanted: Vec<Norm> = lists.iter().map(|k| norm_with(&mt, k)).collect();
    let subtasks = subtask_counts(index);
    entries(index)
        .iter()
        .filter(|e| wanted.contains(&e.norm))
        .map(|e| entry_view(index, e, &mt, &subtasks, today, now))
        .collect()
}

/// The date group a day falls in; `none` is the group of tasks without one.
pub(crate) fn group_heading(day: Option<NaiveDate>, today: NaiveDate, none: Heading) -> Heading {
    match day {
        None => none,
        Some(d) if d < today => Heading::Past,
        Some(d) if d == today => Heading::Today,
        Some(d) if Some(d) == today.succ_opt() => Heading::Tomorrow,
        Some(d) => Heading::On(d),
    }
}

/// The group of `t` when sorted by date, deadline or priority; `None` in other sorts.
fn sort_group(sort: SortMode, t: &TaskRecord, today: NaiveDate, tz: Tz) -> Option<Heading> {
    match sort {
        SortMode::Date => Some(group_heading(
            t.when.as_ref().map(|w| when_date(w, tz)),
            today,
            Heading::NoDate,
        )),
        SortMode::Deadline => Some(group_heading(t.deadline, today, Heading::NoDeadline)),
        SortMode::Priority => Some(Heading::Priority(t.priority.clone())),
        _ => None,
    }
}

/// The text of a heading, e.g. "Sat, Dec 19", or "Sat, Jan 2, 2027" when the
/// day is not in `today`'s year. A priority of the user's own is its own text.
pub fn heading_label(h: &Heading, today: NaiveDate) -> String {
    match h {
        Heading::Past => "Past".into(),
        Heading::Today => "Today".into(),
        Heading::Tomorrow => "Tomorrow".into(),
        Heading::NoDate => "No date".into(),
        Heading::NoDeadline => "No deadline".into(),
        Heading::Priority(None) => "No priority".into(),
        Heading::Priority(Some(p)) => priority_label(p).into(),
        Heading::On(d) if d.year() == today.year() => d.format("%a, %b %-d").to_string(),
        Heading::On(d) => d.format("%a, %b %-d, %Y").to_string(),
    }
}

/// High, Medium or Low; a priority of the user's own is its own text.
pub fn priority_label(p: &str) -> &str {
    match p {
        "H" => "High",
        "M" => "Medium",
        "L" => "Low",
        own => own,
    }
}

/// High, Medium, Low, the user's own values in alphabetical order, none.
fn priority_order(a: &TaskRecord, b: &TaskRecord) -> Ordering {
    let rank = |t: &TaskRecord| match t.priority.as_deref() {
        Some("H") => 0,
        Some("M") => 1,
        Some("L") => 2,
        Some(_) => 3,
        None => 4,
    };
    let text = |t: &TaskRecord| t.priority.clone().unwrap_or_default();
    match rank(a).cmp(&rank(b)) {
        Ordering::Equal if a.priority != b.priority => alphabetical(&text(a), &text(b)),
        by_rank => by_rank,
    }
}

/// By title, whatever the case and accents. "e" goes before "é" when that is
/// all that differs; titles that differ only in case are equal.
fn title_order(a: &TaskRecord, b: &TaskRecord) -> Ordering {
    fold(&a.title)
        .cmp(&fold(&b.title))
        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
}

/// The order of a list's top-level tasks in the list's sort `sort`.
pub(crate) fn list_order(sort: SortMode, tz: Tz, a: &TaskRecord, b: &TaskRecord) -> Ordering {
    match sort {
        SortMode::MyOrder => my_order(a, b),
        SortMode::Date => {
            let da = a.when.as_ref().map(|d| when_instant(d, tz));
            let db = b.when.as_ref().map(|d| when_instant(d, tz));
            match (da, db) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
            .then_with(|| my_order(a, b))
        }
        SortMode::Deadline => match (a.deadline, b.deadline) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| my_order(a, b)),
        SortMode::Title => title_order(a, b).then_with(|| my_order(a, b)),
        SortMode::Priority => {
            priority_order(a, b).then_with(|| list_order(SortMode::Date, tz, a, b))
        }
        SortMode::StarredRecently => match (a.starred_at, b.starred_at) {
            (Some(x), Some(y)) => y.cmp(&x),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| my_order(a, b)),
    }
}

fn entry_view(
    index: &Index,
    entry: &Entry,
    mt: &str,
    subtasks: &HashMap<TaskId, u32>,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> ListView {
    let norm = entry.norm.clone();

    let in_list: Vec<&TaskRecord> = index
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted && norm_with(mt, &t.list) == norm)
        .collect();
    let open: Vec<&TaskRecord> = in_list
        .iter()
        .copied()
        .filter(|t| t.status == TaskStatus::Open && !hidden(index, t, today, now))
        .collect();
    let summary = summarize(entry, open.len());
    let moved: HashMap<TaskId, TaskRecord> = open
        .iter()
        .filter_map(|t| match current::shown(t, today, index.tz) {
            Cow::Owned(m) => Some((t.id, m)),
            Cow::Borrowed(_) => None,
        })
        .collect();
    let open = open.into_iter().map(|t| moved.get(&t.id).unwrap_or(t));

    // A subtask has an Open, same-list parent that is itself top-level.
    let parent_of = |t: &TaskRecord| -> Option<TaskId> {
        let pid = t.parent?;
        let p = index.tasks.get(&pid)?;
        (p.status == TaskStatus::Open && p.parent.is_none() && norm_with(mt, &p.list) == norm)
            .then_some(pid)
    };
    let mut children: HashMap<TaskId, Vec<&TaskRecord>> = HashMap::new();
    let mut top: Vec<&TaskRecord> = Vec::new();
    for t in open {
        match parent_of(t) {
            Some(p) => children.entry(p).or_default().push(t),
            None => top.push(t),
        }
    }

    let tz = index.tz;
    top.sort_by(|a, b| list_order(entry.sort, tz, a, b));

    let mut prev: Option<Heading> = None;
    let open = top
        .into_iter()
        .map(|t| {
            let mut subs = children.remove(&t.id).unwrap_or_default();
            subs.sort_by(|a, b| my_order(a, b));
            let group = sort_group(entry.sort, t, today, tz);
            let heading = if group != prev { group.clone() } else { None };
            prev = group;
            TaskNode {
                task: item(index, t, today, now),
                subtasks: subs
                    .into_iter()
                    .map(|s| item(index, s, today, now))
                    .collect(),
                open_subtasks: subtasks.get(&t.id).copied().unwrap_or(0),
                has_subtasks: subtasks.contains_key(&t.id),
                heading,
            }
        })
        .collect();

    let mut done: Vec<&TaskRecord> = in_list
        .into_iter()
        .filter(|t| t.status == TaskStatus::Completed)
        .collect();
    done.sort_by(|a, b| {
        b.completed_at
            .cmp(&a.completed_at)
            .then_with(|| a.id.0.cmp(&b.id.0))
    });

    ListView {
        list: summary,
        open,
        completed: done
            .into_iter()
            .map(|t| item(index, t, today, now))
            .collect(),
    }
}

/// The tasks of [`starred`], without its headings.
pub fn starred_view(index: &Index, today: NaiveDate, now: DateTime<Utc>) -> Vec<TaskItem> {
    starred(index, today, now)
        .open
        .into_iter()
        .map(|n| n.task)
        .collect()
}

/// Starred, in its sort: Starred recently (the newest star first), or by
/// date, deadline, title or priority (then date) with ties starred recently
/// first. Date, deadline and priority have the headings a list has.
pub fn starred(index: &Index, today: NaiveDate, now: DateTime<Utc>) -> StarredView {
    let tz = index.tz;
    let subtasks = subtask_counts(index);
    let sort = match index.meta.starred_sort {
        SortMode::MyOrder => SortMode::StarredRecently,
        s => s,
    };
    let mut v: Vec<Cow<TaskRecord>> = index
        .tasks
        .values()
        .filter(|t| {
            t.status == TaskStatus::Open && t.starred_at.is_some() && !hidden(index, t, today, now)
        })
        .map(|t| current::shown(t, today, tz))
        .collect();
    let recently = |a: &TaskRecord, b: &TaskRecord| {
        b.starred_at
            .cmp(&a.starred_at)
            .then_with(|| a.id.0.cmp(&b.id.0))
    };
    // Tasks without the key go last.
    fn some_first<T: Ord>(a: Option<T>, b: Option<T>) -> Ordering {
        match (a, b) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
    let by_date = |a: &TaskRecord, b: &TaskRecord| {
        some_first(
            a.when.as_ref().map(|d| when_instant(d, tz)),
            b.when.as_ref().map(|d| when_instant(d, tz)),
        )
    };
    v.sort_by(|a, b| {
        match sort {
            SortMode::Date => by_date(a, b),
            SortMode::Priority => priority_order(a, b).then_with(|| by_date(a, b)),
            SortMode::Deadline => some_first(a.deadline, b.deadline),
            SortMode::Title => title_order(a, b),
            SortMode::StarredRecently | SortMode::MyOrder => Ordering::Equal,
        }
        .then_with(|| recently(a, b))
    });
    let mut prev: Option<Heading> = None;
    let open = v
        .into_iter()
        .map(|t| {
            let group = sort_group(sort, &t, today, tz);
            let heading = if group != prev { group.clone() } else { None };
            prev = group;
            TaskNode {
                task: item(index, &t, today, now),
                subtasks: Vec::new(),
                open_subtasks: subtasks.get(&t.id).copied().unwrap_or(0),
                has_subtasks: subtasks.contains_key(&t.id),
                heading,
            }
        })
        .collect();
    StarredView { sort, open }
}

/// `None` for unknown and Deleted tasks.
pub fn task(index: &Index, id: TaskId, today: NaiveDate, now: DateTime<Utc>) -> Option<TaskItem> {
    index
        .task(id)
        .filter(|t| t.status != TaskStatus::Deleted)
        .map(|t| item(index, &current::shown(t, today, index.tz), today, now))
}

/// When the task reminds, and whether it is date-only (then at `all_day_at`).
fn fires(t: &TaskRecord, all_day_at: Option<NaiveTime>, tz: Tz) -> Option<(DateTime<Utc>, bool)> {
    match t.when.as_ref()? {
        When::At(at) => Some((*at, false)),
        When::AllDay(d) => Some((local_instant(*d, all_day_at?, tz)?, true)),
    }
}

/// The end of the task's wait, or its parent's if that is later.
fn wait_end(index: &Index, t: &TaskRecord) -> Option<DateTime<Utc>> {
    let parent = t.parent.and_then(|p| index.tasks.get(&p));
    t.wait.max(parent.and_then(|p| p.wait))
}

/// The reminders due from `from` until `to`. A repeat has one for each of its
/// occurrences: the stored one, and those it moves on to if that is missed.
pub fn reminders(
    index: &Index,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    all_day_at: Option<NaiveTime>,
) -> Vec<Reminder> {
    let mut out: Vec<Reminder> = index
        .tasks
        .values()
        .filter(|t| t.status == TaskStatus::Open && !superseded(index, t))
        .flat_map(|t| {
            let mut all = vec![Cow::Borrowed(t)];
            if let Some(day) = t.when.as_ref().map(|w| when_date(w, index.tz)) {
                let local = |t: DateTime<Utc>| t.with_timezone(&index.tz).date_naive();
                let first = (local(from) - day).num_days();
                current::each_later(t, local(to), index.tz, |days| {
                    if days >= first {
                        all.push(Cow::Owned(current::moved_by(t, days, index.tz)));
                    }
                });
            }
            all
        })
        .filter_map(|t| {
            let (fire_at, all_day) = fires(&t, all_day_at, index.tz)?;
            // A task still waiting at its fire time is not reminded; judged at
            // the fire time (not the clock), so a reminder planned ahead for
            // after the wait is kept.
            if wait_end(index, &t).is_some_and(|w| w > fire_at) {
                return None;
            }
            (from <= fire_at && fire_at < to).then(|| Reminder {
                task: t.id,
                title: t.title.clone(),
                fire_at,
                all_day,
                nag: t.nag,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.fire_at
            .cmp(&b.fire_at)
            .then_with(|| a.task.0.cmp(&b.task.0))
    });
    out
}

/// The tasks that keep reminding, one entry each: the occurrence that shows on
/// `now`'s day, however long overdue, if it starts before `to`. A task that
/// was waiting at its time starts when the wait ends.
pub fn nagging(
    index: &Index,
    now: DateTime<Utc>,
    to: DateTime<Utc>,
    all_day_at: Option<NaiveTime>,
) -> Vec<Nag> {
    let today = now.with_timezone(&index.tz).date_naive();
    let mut out: Vec<Nag> = index
        .tasks
        .values()
        .filter(|t| t.status == TaskStatus::Open && !superseded(index, t))
        .filter_map(|stored| {
            let every = stored.nag?;
            let t = current::shown(stored, today, index.tz);
            let (fire_at, all_day) = fires(&t, all_day_at, index.tz)?;
            let start = wait_end(index, &t).map_or(fire_at, |w| w.max(fire_at));
            let until = current::moves_on(stored, today, index.tz)
                .and_then(|d| local_instant(d, NaiveTime::MIN, index.tz));
            (start < to && until.is_none_or(|u| start < u)).then(|| Nag {
                task: t.id,
                title: t.title.clone(),
                fire_at,
                start,
                every,
                until,
                all_day,
            })
        })
        .collect();
    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.task.0.cmp(&b.task.0)));
    out
}

/// [`reminders`] and [`nagging`] for a device that does both, without the
/// single reminders that a repeating one stands for.
pub fn reminder_set(
    index: &Index,
    now: DateTime<Utc>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    all_day_at: Option<NaiveTime>,
) -> ReminderSet {
    let nags = nagging(index, now, to, all_day_at);
    let fire_at: HashMap<TaskId, DateTime<Utc>> =
        nags.iter().map(|n| (n.task, n.fire_at)).collect();
    let mut once = reminders(index, from, to, all_day_at);
    // Later occurrences stay: they are armed as the fallback for a device that
    // runs nothing until then.
    once.retain(|r| fire_at.get(&r.task).is_none_or(|at| r.fire_at > *at));
    ReminderSet { once, nags }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Record, parse_record};
    use chrono::{NaiveDate, TimeZone};
    use chrono_tz::{America::Los_Angeles, Tz};
    use std::collections::HashMap;
    use uuid::Uuid;

    fn td() -> NaiveDate {
        crate::test_support::today()
    }
    fn nn() -> DateTime<Utc> {
        crate::test_support::now()
    }
    fn u(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }
    fn ts(s: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(s, 0).unwrap()
    }
    fn task(n: u128, title: &str, list: ListKey) -> TaskRecord {
        TaskRecord {
            id: TaskId(u(n)),
            title: title.into(),
            details: String::new(),
            list,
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
    fn list_rec(n: u128, name: &str, order: Option<&str>) -> ListRecord {
        ListRecord {
            uuid: u(n),
            name: name.into(),
            order: order.map(String::from),
            sort: SortMode::MyOrder,
            deleted: false,
        }
    }
    fn meta() -> MetaRecord {
        MetaRecord {
            schema: 3,
            my_tasks_name: None,
            my_tasks_order: None,
            my_tasks_sort: SortMode::MyOrder,
            starred_sort: SortMode::StarredRecently,
        }
    }
    fn build(tasks: Vec<TaskRecord>, lists: Vec<ListRecord>, meta: Option<MetaRecord>) -> Index {
        let mut recs: Vec<(Uuid, Record)> = tasks
            .into_iter()
            .map(|t| (t.id.0, Record::Task(t)))
            .collect();
        recs.extend(lists.into_iter().map(|l| (l.uuid, Record::List(l))));
        if let Some(m) = meta {
            recs.push((u(9999), Record::Meta(m)));
        }
        Index::from_records(recs, Tz::UTC)
    }
    fn named(s: &str) -> ListKey {
        ListKey::Named(s.into())
    }
    fn titles(v: &ListView) -> Vec<String> {
        v.open.iter().map(|n| n.task.title.clone()).collect()
    }

    #[test]
    fn lists_merge_records_and_projects() {
        let idx = build(
            vec![
                task(1, "a", named("work")),
                task(2, "b", named("Errands")),
                task(3, "c", named("errands")),
                task(4, "d", ListKey::MyTasks),
            ],
            vec![
                list_rec(10, "Work", Some("a")),
                list_rec(11, "work", Some("b")),
            ],
            None,
        );
        let ls = lists(&idx, td(), nn());
        let names: Vec<_> = ls.iter().map(|l| l.name.as_str()).collect();
        // My Tasks first (no order), then Work (ordered), then Errands (unordered).
        assert_eq!(names, vec!["My Tasks", "Work", "Errands"]);
        assert_eq!(ls[1].key, named("Work"));
        assert_eq!(ls[1].open_count, 1);
        // Two spellings tie one-one: the lexicographically first wins, as the key too.
        assert_eq!(ls[2].key, named("Errands"));
        assert_eq!(ls[2].open_count, 2);
        assert_eq!(ls[0].open_count, 1);
    }

    #[test]
    fn synced_record_named_my_tasks_does_not_duplicate() {
        let idx = build(
            vec![
                task(1, "a", named("my tasks")),
                task(2, "b", ListKey::MyTasks),
            ],
            vec![list_rec(10, "my tasks ", Some("a"))],
            Some(meta()),
        );
        let ls = lists(&idx, td(), nn());
        assert_eq!(ls.len(), 1, "{ls:?}");
        assert_eq!(ls[0].name, "My Tasks");
        assert_eq!(ls[0].key, ListKey::MyTasks);
        assert_eq!(ls[0].open_count, 2);
        let v = list_view(&idx, &ListKey::MyTasks, td(), nn()).unwrap();
        assert_eq!(v.open.len(), 2);
        let v = list_view(&idx, &named("my tasks"), td(), nn()).unwrap();
        assert_eq!(v.open.len(), 2);
    }

    #[test]
    #[ignore = "performance budget; run with --release -- --ignored"]
    fn lists_linear() {
        let lists_n = 2000u128;
        let tasks: Vec<TaskRecord> = (0..20_000u128)
            .map(|i| task(100_000 + i, "t", named(&format!("List {}", i % lists_n))))
            .collect();
        let recs: Vec<ListRecord> = (0..lists_n)
            .map(|i| list_rec(1 + i, &format!("List {i}"), None))
            .collect();
        let idx = build(tasks, recs, Some(meta()));
        let start = std::time::Instant::now();
        let ls = lists(&idx, td(), nn());
        let took = start.elapsed();
        eprintln!("lists(): {} entries in {took:?}", ls.len());
        assert_eq!(ls.len(), lists_n as usize + 1);
        assert_eq!(ls.iter().map(|l| l.open_count).sum::<usize>(), 20_000);
        #[cfg(not(debug_assertions))]
        assert!(took < std::time::Duration::from_millis(200), "{took:?}");
    }

    #[test]
    fn lists_my_tasks_renamed() {
        let mut m = meta();
        m.my_tasks_name = Some("Inbox".into());
        let idx = build(vec![], vec![], Some(m));
        let ls = lists(&idx, td(), nn());
        assert_eq!(ls.len(), 1);
        assert_eq!(ls[0].name, "Inbox");
        assert_eq!(ls[0].key, ListKey::MyTasks);
    }

    #[test]
    fn my_tasks_with_order_sorts_by_it_and_deleted_only_project_hidden() {
        let mut m = meta();
        m.my_tasks_order = Some("m".into());
        let mut dead = task(5, "x", named("Ghost"));
        dead.status = TaskStatus::Deleted;
        let idx = build(
            vec![dead],
            vec![list_rec(1, "A", Some("a")), list_rec(2, "Z", Some("z"))],
            Some(m),
        );
        let names: Vec<_> = lists(&idx, td(), nn())
            .into_iter()
            .map(|l| l.name)
            .collect();
        assert_eq!(names, vec!["A", "My Tasks", "Z"]);
    }

    #[test]
    fn unknown_list_is_not_found_and_case_insensitive_match() {
        let idx = build(vec![task(1, "a", named("Work"))], vec![], None);
        assert!(list_view(&idx, &named("Nope"), td(), nn()).is_err());
        let v = list_view(&idx, &named("  wORK "), td(), nn()).unwrap();
        assert_eq!(titles(&v), vec!["a"]);
        assert_eq!(v.list.name, "Work");
        // empty project is My Tasks
        let v = list_view(&idx, &named(""), td(), nn()).unwrap();
        assert_eq!(v.list.key, ListKey::MyTasks);
    }

    #[test]
    fn list_view_sort_modes() {
        let mk = |n: u128, title: &str, order: &str| {
            let mut t = task(n, title, named("L"));
            t.order = Some(order.into());
            t
        };
        let mut a = mk(1, "a", "d");
        let mut b = mk(2, "b", "c");
        let mut c = mk(3, "c", "b");
        let mut d = mk(4, "d", "a");
        // MyOrder
        let l = |s: SortMode| {
            let mut r = list_rec(100, "L", None);
            r.sort = s;
            r
        };
        let idx = build(
            vec![a.clone(), b.clone(), c.clone(), d.clone()],
            vec![l(SortMode::MyOrder)],
            None,
        );
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["d", "c", "b", "a"]
        );
        // unordered tasks last, entry descending
        let mut e = task(5, "e", named("L"));
        e.entry = Some(ts(10));
        let mut f = task(6, "f", named("L"));
        f.entry = Some(ts(20));
        let idx = build(vec![a.clone(), e, f], vec![l(SortMode::MyOrder)], None);
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["a", "f", "e"]
        );

        // Date
        a.when = Some(When::At(ts(300)));
        b.when = None;
        c.when = Some(When::At(ts(100)));
        d.when = Some(When::At(ts(200)));
        let idx = build(
            vec![a.clone(), b.clone(), c.clone(), d.clone()],
            vec![l(SortMode::Date)],
            None,
        );
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["c", "d", "a", "b"]
        );

        // StarredRecently
        a.when = None;
        c.when = None;
        d.when = None;
        a.starred_at = Some(ts(5));
        c.starred_at = Some(ts(50));
        let idx = build(vec![a, b, c, d], vec![l(SortMode::StarredRecently)], None);
        // starred desc: c, a; unstarred by MyOrder: d(a), b(c)
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["c", "a", "d", "b"]
        );
    }

    #[test]
    fn subtasks_nested_and_malformed_links_surface() {
        let l = named("L");
        let mut parent = task(1, "parent", l.clone());
        parent.order = Some("a".into());
        let mut ok = task(2, "ok-child", l.clone());
        ok.parent = Some(parent.id);
        ok.order = Some("a".into());
        let mut dead_parent = task(3, "dead-parent", l.clone());
        dead_parent.status = TaskStatus::Deleted;
        let mut c_dead = task(4, "child-of-deleted", l.clone());
        c_dead.parent = Some(dead_parent.id);
        let other = task(5, "other-list-parent", named("M"));
        let mut c_other = task(6, "child-of-other-list", l.clone());
        c_other.parent = Some(other.id);
        let mut c_sub = task(7, "grandchild", l.clone());
        c_sub.parent = Some(ok.id);
        let mut c_missing = task(8, "orphan", l.clone());
        c_missing.parent = Some(TaskId(u(404)));
        let mut c_self = task(9, "self", l.clone());
        c_self.parent = Some(c_self.id);

        let idx = build(
            vec![
                parent,
                ok,
                dead_parent,
                c_dead,
                other,
                c_other,
                c_sub,
                c_missing,
                c_self,
            ],
            vec![],
            None,
        );
        let v = list_view(&idx, &l, td(), nn()).unwrap();
        let top: Vec<_> = titles(&v);
        assert_eq!(top[0], "parent");
        let node = &v.open[0];
        assert_eq!(node.subtasks.len(), 1);
        assert_eq!(node.subtasks[0].title, "ok-child");
        for t in [
            "child-of-deleted",
            "child-of-other-list",
            "grandchild",
            "orphan",
            "self",
        ] {
            assert!(top.contains(&t.to_string()), "{t} missing from top level");
        }
        // 1 parent + 5 surfaced; ok-child nested; deleted excluded; nothing lost
        assert_eq!(top.len(), 6);
    }

    #[test]
    fn completed_section_flat_desc() {
        let l = named("L");
        let mut p = task(1, "p", l.clone());
        p.status = TaskStatus::Completed;
        p.completed_at = Some(ts(10));
        let mut c = task(2, "c", l.clone());
        c.parent = Some(p.id);
        c.status = TaskStatus::Completed;
        c.completed_at = Some(ts(30));
        let mut d = task(3, "d", l.clone());
        d.status = TaskStatus::Completed;
        d.completed_at = Some(ts(20));
        let idx = build(vec![p, c, d], vec![], None);
        let v = list_view(&idx, &l, td(), nn()).unwrap();
        let done: Vec<_> = v.completed.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(done, vec!["c", "d", "p"]);
        assert!(v.completed.iter().all(|t| t.completed));
        assert!(v.open.is_empty());
    }

    #[test]
    fn starred_view_across_lists() {
        let mut a = task(1, "a", named("X"));
        a.starred_at = Some(ts(1));
        let mut b = task(2, "b", ListKey::MyTasks);
        b.starred_at = Some(ts(2));
        let mut c = task(3, "c", ListKey::MyTasks);
        c.starred_at = Some(ts(3));
        c.status = TaskStatus::Completed;
        let idx = build(vec![a, b, c, task(4, "d", ListKey::MyTasks)], vec![], None);
        let v = starred_view(&idx, td(), nn());
        let t: Vec<_> = v.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(t, vec!["b", "a"]);
        assert!(v.iter().all(|t| t.starred));
        assert_eq!(task_lookup(&idx, 1).unwrap().title, "a");
        assert!(task_lookup(&idx, 77).is_none());
    }
    /// A node counts every open subtask completing it completes: waiting ones
    /// and ones in other lists too, not completed or deleted ones. Starred's
    /// flat nodes as well.
    #[test]
    fn nodes_count_open_subtasks_the_view_does_not_show() {
        let sub = |n: u128, title: &str, list: ListKey, parent: u128| TaskRecord {
            parent: Some(TaskId(u(parent))),
            ..task(n, title, list)
        };
        let mut p = task(1, "p", ListKey::MyTasks);
        p.starred_at = Some(ts(1));
        let mut done = sub(13, "done", ListKey::MyTasks, 1);
        done.status = TaskStatus::Completed;
        let mut gone = sub(14, "gone", ListKey::MyTasks, 1);
        gone.status = TaskStatus::Deleted;
        let mut waiting = sub(12, "waiting", ListKey::MyTasks, 1);
        waiting.wait = Some(nn() + Duration::days(3));
        let idx = build(
            vec![
                p,
                sub(11, "shown", ListKey::MyTasks, 1),
                waiting,
                done,
                gone,
                sub(15, "elsewhere", named("Work"), 1),
                task(2, "alone", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        let v = list_view(&idx, &ListKey::MyTasks, td(), nn()).unwrap();
        let got: HashMap<&str, (usize, u32)> = v
            .open
            .iter()
            .map(|n| (n.task.title.as_str(), (n.subtasks.len(), n.open_subtasks)))
            .collect();
        assert_eq!(got["p"], (1, 3));
        assert_eq!(got["alone"], (0, 0));
        let v = all_tasks(&idx, &[ListKey::MyTasks], td(), nn());
        assert_eq!(v[0].open[0].open_subtasks, 3);
        let s = starred(&idx, td(), nn());
        assert_eq!(s.open[0].task.title, "p");
        assert_eq!(s.open[0].open_subtasks, 3);
    }

    /// A node has subtasks while any isn't deleted, completed ones and ones in
    /// other lists too: the store's rule for "can't repeat".
    #[test]
    fn nodes_have_subtasks_while_any_is_not_deleted() {
        let sub = |n: u128, list: ListKey, parent: u128, status: TaskStatus| TaskRecord {
            parent: Some(TaskId(u(parent))),
            status,
            ..task(n, "s", list)
        };
        let mut done_here = task(1, "done here", ListKey::MyTasks);
        done_here.starred_at = Some(ts(1));
        let idx = build(
            vec![
                done_here,
                sub(11, ListKey::MyTasks, 1, TaskStatus::Completed),
                task(2, "done elsewhere", ListKey::MyTasks),
                sub(12, named("Work"), 2, TaskStatus::Completed),
                task(3, "deleted only", ListKey::MyTasks),
                sub(13, ListKey::MyTasks, 3, TaskStatus::Deleted),
                task(4, "open", ListKey::MyTasks),
                sub(14, ListKey::MyTasks, 4, TaskStatus::Open),
                task(5, "none", ListKey::MyTasks),
            ],
            vec![],
            None,
        );
        let v = list_view(&idx, &ListKey::MyTasks, td(), nn()).unwrap();
        let got: HashMap<&str, (bool, u32)> = v
            .open
            .iter()
            .map(|n| (n.task.title.as_str(), (n.has_subtasks, n.open_subtasks)))
            .collect();
        assert_eq!(got["done here"], (true, 0));
        assert_eq!(got["done elsewhere"], (true, 0));
        assert_eq!(got["deleted only"], (false, 0));
        assert_eq!(got["open"], (true, 1));
        assert_eq!(got["none"], (false, 0));
        let s = starred(&idx, td(), nn());
        assert!(s.open[0].has_subtasks);
    }

    fn task_lookup(idx: &Index, n: u128) -> Option<TaskItem> {
        super::task(idx, TaskId(u(n)), td(), nn())
    }

    #[test]
    fn index_keeps_last_meta_default_when_none() {
        let idx = build(vec![], vec![], None);
        assert_eq!(idx.meta, meta());
    }

    #[test]
    fn index_tolerates_taskwarrior_data() {
        let m = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let recs = vec![
            (
                u(1),
                parse_record(
                    u(1),
                    &m(&[
                        ("status", "pending"),
                        ("description", "Mow lawn"),
                        ("project", "Home.Garden"),
                        ("entry", "1700000000"),
                        ("modified", "1700000001"),
                        ("tag_home", ""),
                        ("tag_chore", ""),
                        ("annotation_1700000002", "bring gloves"),
                        ("priority", "H"),
                        ("urgency", "3.1"),
                    ]),
                    Tz::UTC,
                ),
            ),
            (
                u(2),
                parse_record(
                    u(2),
                    &m(&[
                        ("status", "recurring"),
                        ("description", "r"),
                        ("project", "Rec"),
                    ]),
                    Tz::UTC,
                ),
            ),
            (
                u(3),
                parse_record(
                    u(3),
                    &m(&[
                        ("status", "waiting"),
                        ("description", "w"),
                        ("wait", "1700000000"),
                    ]),
                    Tz::UTC,
                ),
            ),
        ];
        let idx = Index::from_records(recs, Tz::UTC);
        let ls = lists(&idx, td(), nn());
        assert!(ls.iter().any(|l| l.name == "Home.Garden"));
        assert!(!ls.iter().any(|l| l.name == "Rec"));
        let v = list_view(&idx, &named("Home.Garden"), td(), nn()).unwrap();
        assert_eq!(titles(&v), vec!["Mow lawn"]);
        let my = list_view(&idx, &ListKey::MyTasks, td(), nn()).unwrap();
        assert_eq!(titles(&my), vec!["w"]);
    }

    #[test]
    fn reminders_window_allday_and_timed() {
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        let mut allday = task(1, "allday", ListKey::MyTasks);
        allday.when = Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap()));
        let at = Los_Angeles
            .with_ymd_and_hms(2026, 12, 5, 9, 0, 0)
            .unwrap()
            .with_timezone(&Utc);
        let mut timed = task(2, "timed", ListKey::MyTasks);
        timed.when = Some(When::At(at - chrono::Duration::hours(2)));
        let mut done = task(3, "done", ListKey::MyTasks);
        done.when = Some(When::At(at));
        done.status = TaskStatus::Completed;
        let nodate = task(4, "nodate", ListKey::MyTasks);
        let mut late = task(5, "late", ListKey::MyTasks);
        late.when = Some(When::At(at + chrono::Duration::days(3)));
        let idx = Index::from_records(
            [allday, timed, done, nodate, late]
                .into_iter()
                .map(|t| (t.id.0, Record::Task(t))),
            Los_Angeles,
        );
        let from = at - chrono::Duration::hours(3);
        let to = at + chrono::Duration::days(1);
        let r = reminders(&idx, from, to, nine);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].title, "timed");
        assert!(!r[0].all_day);
        assert_eq!(r[1].title, "allday");
        assert!(r[1].all_day);
        assert_eq!(r[1].fire_at, at);
        // `to` is exclusive, `from` inclusive
        assert_eq!(reminders(&idx, at, at, nine).len(), 0);
        assert_eq!(
            reminders(&idx, at, at + chrono::Duration::seconds(1), nine).len(),
            1
        );
        // all-day skipped without a time
        let r = reminders(&idx, from, to, None);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].title, "timed");
    }

    #[test]
    fn sort_deadline_and_title() {
        let l = |s: SortMode| {
            let mut r = list_rec(100, "L", None);
            r.sort = s;
            r
        };
        let d = |day: u32| Some(NaiveDate::from_ymd_opt(2026, 3, day).unwrap());
        let mk = |n: u128, title: &str, order: &str, deadline| {
            let mut t = task(n, title, named("L"));
            t.order = Some(order.into());
            t.deadline = deadline;
            t
        };
        // My order: a, b, c, d, e.
        let tasks = vec![
            mk(1, "banana", "a", d(9)),
            mk(2, "Apple", "b", None),
            mk(3, "cherry", "c", d(2)),
            mk(4, "apple pie", "d", d(9)),
            mk(5, "Zed", "e", None),
        ];
        let idx = build(tasks.clone(), vec![l(SortMode::Deadline)], None);
        // Earliest first; ties and no-deadline tasks fall back to my order.
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["cherry", "banana", "apple pie", "Apple", "Zed"]
        );
        let idx = build(tasks.clone(), vec![l(SortMode::Title)], None);
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["Apple", "apple pie", "banana", "cherry", "Zed"]
        );
        // Subtasks stay in my order under their parent.
        let mut s1 = mk(6, "z-sub", "a", d(20));
        s1.parent = Some(TaskId(u(1)));
        let mut s2 = mk(7, "a-sub", "b", d(1));
        s2.parent = Some(TaskId(u(1)));
        let mut all = tasks;
        all.extend([s1, s2]);
        for mode in [SortMode::Deadline, SortMode::Title] {
            let idx = build(all.clone(), vec![l(mode)], None);
            let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
            let banana = v.open.iter().find(|n| n.task.title == "banana").unwrap();
            let subs: Vec<_> = banana.subtasks.iter().map(|t| t.title.as_str()).collect();
            assert_eq!(subs, vec!["z-sub", "a-sub"]);
        }
        // The view model carries the deadline.
        let idx = build(all, vec![l(SortMode::Deadline)], None);
        assert_eq!(task_lookup(&idx, 3).unwrap().deadline, d(2));
    }

    #[test]
    fn deadline_never_reminds() {
        let mut t = task(1, "due soon", ListKey::MyTasks);
        t.when = Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 12, 2).unwrap()));
        t.deadline = Some(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap());
        let idx = Index::from_records([(t.id.0, Record::Task(t))], Los_Angeles);
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        let at = |d: u32, h: u32| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        // The deadline day (5th, local) has no reminder.
        assert!(reminders(&idx, at(5, 8), at(6, 8), nine).is_empty());
        // The `when` day (2nd, 09:00 local = 17:00 UTC) has exactly one.
        assert_eq!(reminders(&idx, at(2, 8), at(3, 8), nine).len(), 1);
    }

    #[test]
    fn parent_cycle_surfaces_both_tasks_at_top_level() {
        let l = named("L");
        let mut a = task(1, "a", l.clone());
        let mut b = task(2, "b", l.clone());
        a.order = Some("a".into());
        b.order = Some("b".into());
        a.parent = Some(b.id);
        b.parent = Some(a.id);
        let idx = build(vec![a, b], vec![], None);
        let v = list_view(&idx, &l, td(), nn()).unwrap();
        assert_eq!(titles(&v), vec!["a", "b"]);
        assert!(v.open.iter().all(|n| n.subtasks.is_empty()));
        assert_eq!(v.list.open_count, 2);
    }

    #[test]
    fn date_sort_ties_fall_back_to_my_order() {
        let mut r = list_rec(100, "L", None);
        r.sort = SortMode::Date;
        let mk = |n: u128, title: &str, order: &str, when: Option<When>| {
            let mut t = task(n, title, named("L"));
            t.order = Some(order.into());
            t.when = when;
            t
        };
        let same = Some(When::At(ts(500)));
        let idx = build(
            vec![
                mk(1, "late-b", "b", same.clone()),
                mk(2, "late-a", "a", same.clone()),
                mk(3, "none-b", "d", None),
                mk(4, "none-a", "c", None),
                mk(5, "early", "z", Some(When::At(ts(1)))),
            ],
            vec![r],
            None,
        );
        assert_eq!(
            titles(&list_view(&idx, &named("L"), td(), nn()).unwrap()),
            vec!["early", "late-a", "late-b", "none-a", "none-b"]
        );
    }

    fn dated(n: u128, title: &str, when: Option<When>, deadline: Option<NaiveDate>) -> TaskRecord {
        let mut t = task(n, title, named("L"));
        t.order = Some(format!("{n:03}"));
        t.when = when;
        t.deadline = deadline;
        t
    }
    fn heads(v: &ListView) -> Vec<Option<Heading>> {
        v.open.iter().map(|n| n.heading.clone()).collect()
    }
    fn sorted_list(mode: SortMode) -> ListRecord {
        let mut r = list_rec(100, "L", None);
        r.sort = mode;
        r
    }
    fn day(n: i64) -> NaiveDate {
        td() + Duration::days(n)
    }

    #[test]
    fn date_sort_groups() {
        let d = |n: i64| Some(When::AllDay(day(n)));
        let timed = Some(When::At(
            Utc.from_utc_datetime(&day(0).and_hms_opt(23, 0, 0).unwrap()),
        ));
        let idx = build(
            vec![
                dated(1, "yesterday", d(-1), None),
                dated(2, "five ago", d(-5), None),
                dated(3, "today", d(0), None),
                dated(4, "today timed", timed, None),
                dated(5, "tomorrow", d(1), None),
                dated(6, "plus3", d(3), None),
                dated(7, "none", None, None),
            ],
            vec![sorted_list(SortMode::Date)],
            None,
        );
        let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
        assert_eq!(
            titles(&v),
            vec![
                "five ago",
                "yesterday",
                "today",
                "today timed",
                "tomorrow",
                "plus3",
                "none"
            ]
        );
        assert_eq!(
            heads(&v),
            vec![
                Some(Heading::Past),
                None,
                Some(Heading::Today),
                None,
                Some(Heading::Tomorrow),
                Some(Heading::On(day(3))),
                Some(Heading::NoDate),
            ]
        );
    }

    #[test]
    fn deadline_sort_groups() {
        let idx = build(
            vec![
                dated(1, "past", None, Some(day(-2))),
                dated(2, "today", None, Some(day(0))),
                dated(3, "none", None, None),
            ],
            vec![sorted_list(SortMode::Deadline)],
            None,
        );
        let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
        assert_eq!(
            heads(&v),
            vec![
                Some(Heading::Past),
                Some(Heading::Today),
                Some(Heading::NoDeadline)
            ]
        );
    }

    fn with_priority(mut t: TaskRecord, priority: &str) -> TaskRecord {
        t.priority = Some(priority.into());
        t
    }
    fn priority_heading(p: &str) -> Option<Heading> {
        Some(Heading::Priority(Some(p.into())))
    }

    #[test]
    fn priority_sort_groups() {
        let d = |n: i64| Some(When::AllDay(day(n)));
        let mut sub = with_priority(dated(20, "high sub", None, None), "H");
        sub.parent = Some(TaskId(u(2)));
        let mut first = dated(21, "first sub", None, None);
        first.order = Some("0".into());
        first.parent = Some(TaskId(u(2)));
        let idx = build(
            vec![
                dated(1, "none, no date", None, None),
                dated(2, "none, today", d(0), None),
                with_priority(dated(3, "someday", d(0), None), "someday"),
                with_priority(dated(4, "later", None, None), "later"),
                with_priority(dated(5, "Now", None, None), "Now"),
                with_priority(dated(6, "low", None, None), "L"),
                with_priority(dated(7, "medium", None, None), "M"),
                with_priority(dated(8, "high, no date", None, None), "H"),
                with_priority(dated(9, "high, no date either", None, None), "H"),
                with_priority(dated(10, "high, tomorrow", d(1), None), "H"),
                with_priority(dated(11, "high, late", d(-3), None), "H"),
                with_priority(dated(12, "high, tomorrow too", d(1), None), "H"),
                sub,
                first,
            ],
            vec![sorted_list(SortMode::Priority)],
            None,
        );
        let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
        // By date within a group, then in My order.
        assert_eq!(
            titles(&v),
            vec![
                "high, late",
                "high, tomorrow",
                "high, tomorrow too",
                "high, no date",
                "high, no date either",
                "medium",
                "low",
                "later",
                "Now",
                "someday",
                "none, today",
                "none, no date",
            ]
        );
        assert_eq!(
            heads(&v),
            vec![
                priority_heading("H"),
                None,
                None,
                None,
                None,
                priority_heading("M"),
                priority_heading("L"),
                priority_heading("later"),
                priority_heading("Now"),
                priority_heading("someday"),
                Some(Heading::Priority(None)),
                None,
            ]
        );
        // A High subtask doesn't lift its parent, and stays in My order.
        let subs: Vec<_> = v.open[10].subtasks.iter().map(|t| &t.title).collect();
        assert_eq!(subs, ["first sub", "high sub"]);
    }

    #[test]
    fn timed_task_grouped_in_account_zone() {
        // 03:00Z on Dec 12 is 19:00 on Dec 11 in Los Angeles.
        let mut t = dated(
            1,
            "timed",
            Some(When::At(
                Utc.with_ymd_and_hms(2026, 12, 12, 3, 0, 0).unwrap(),
            )),
            None,
        );
        t.order = Some("a".into());
        let mut idx = build(vec![t], vec![sorted_list(SortMode::Date)], None);
        idx.tz = Los_Angeles;
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let v = list_view(&idx, &named("L"), today, nn()).unwrap();
        assert_eq!(heads(&v), vec![Some(Heading::Today)]);
    }

    #[test]
    fn subtasks_carry_no_heading() {
        let parent = dated(1, "parent", Some(When::AllDay(day(0))), None);
        let mut sub = dated(2, "sub", Some(When::AllDay(day(1))), None);
        sub.parent = Some(TaskId(u(1)));
        let idx = build(vec![parent, sub], vec![sorted_list(SortMode::Date)], None);
        let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
        assert_eq!(v.open.len(), 1);
        assert_eq!(v.open[0].heading, Some(Heading::Today));
        assert_eq!(v.open[0].subtasks.len(), 1);
    }

    #[test]
    fn other_sorts_have_no_headings() {
        for mode in [
            SortMode::MyOrder,
            SortMode::Title,
            SortMode::StarredRecently,
        ] {
            let idx = build(
                vec![
                    dated(1, "a", Some(When::AllDay(day(-1))), Some(day(0))),
                    dated(2, "b", None, None),
                ],
                vec![sorted_list(mode)],
                None,
            );
            let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
            assert_eq!(heads(&v), vec![None, None], "{mode:?}");
        }
    }

    /// Starred tasks in several lists, starred at 1 to 4, with dates,
    /// deadlines and titles in other orders.
    fn starred_index(sort: SortMode) -> Index {
        let mk = |n: u128, title: &str, list: ListKey, when: Option<i64>, deadline: Option<i64>| {
            let mut t = task(n, title, list);
            t.starred_at = Some(ts(n as i64));
            t.when = when.map(|d| When::AllDay(day(d)));
            t.deadline = deadline.map(day);
            t
        };
        let mut done = mk(9, "done", ListKey::MyTasks, Some(0), Some(0));
        done.status = TaskStatus::Completed;
        build(
            vec![
                mk(1, "banana", named("X"), Some(1), None),
                mk(2, "Apple", ListKey::MyTasks, None, Some(-3)),
                mk(3, "cherry", named("Y"), Some(-2), Some(0)),
                mk(4, "date", ListKey::MyTasks, Some(1), Some(5)),
                task(5, "unstarred", ListKey::MyTasks),
                done,
            ],
            vec![],
            Some(MetaRecord {
                starred_sort: sort,
                ..meta()
            }),
        )
    }

    fn starred_titles(v: &StarredView) -> Vec<&str> {
        v.open.iter().map(|n| n.task.title.as_str()).collect()
    }

    fn starred_heads(v: &StarredView) -> Vec<Option<Heading>> {
        v.open.iter().map(|n| n.heading.clone()).collect()
    }

    #[test]
    fn starred_sorted_recently_by_default() {
        let v = starred(&starred_index(SortMode::StarredRecently), td(), nn());
        assert_eq!(v.sort, SortMode::StarredRecently);
        assert_eq!(starred_titles(&v), ["date", "cherry", "Apple", "banana"]);
        assert_eq!(starred_heads(&v), [None, None, None, None]);
        assert!(v.open.iter().all(|n| n.subtasks.is_empty()));
        // With no settings record at all, too.
        let mut idx = starred_index(SortMode::StarredRecently);
        idx.meta = MetaRecord::default();
        assert_eq!(starred(&idx, td(), nn()).sort, SortMode::StarredRecently);
    }

    #[test]
    fn starred_sorted_by_date_with_headings() {
        let v = starred(&starred_index(SortMode::Date), td(), nn());
        assert_eq!(v.sort, SortMode::Date);
        // Ties (banana and date, both tomorrow) go starred recently first.
        assert_eq!(starred_titles(&v), ["cherry", "date", "banana", "Apple"]);
        assert_eq!(
            starred_heads(&v),
            [
                Some(Heading::Past),
                Some(Heading::Tomorrow),
                None,
                Some(Heading::NoDate)
            ]
        );
    }

    #[test]
    fn starred_sorted_by_deadline_with_headings() {
        let v = starred(&starred_index(SortMode::Deadline), td(), nn());
        assert_eq!(starred_titles(&v), ["Apple", "cherry", "date", "banana"]);
        assert_eq!(
            starred_heads(&v),
            [
                Some(Heading::Past),
                Some(Heading::Today),
                Some(Heading::On(day(5))),
                Some(Heading::NoDeadline)
            ]
        );
    }

    #[test]
    fn starred_sorted_by_priority_with_headings() {
        let mut idx = starred_index(SortMode::Priority);
        for (n, p) in [(1, "H"), (3, "later"), (4, "H")] {
            let t = idx.tasks.get_mut(&TaskId(u(n))).unwrap();
            t.priority = Some(p.into());
        }
        let v = starred(&idx, td(), nn());
        assert_eq!(v.sort, SortMode::Priority);
        // Two High ones for tomorrow: starred recently first.
        assert_eq!(starred_titles(&v), ["date", "banana", "cherry", "Apple"]);
        assert_eq!(
            starred_heads(&v),
            [
                priority_heading("H"),
                None,
                priority_heading("later"),
                Some(Heading::Priority(None))
            ]
        );
    }

    #[test]
    fn own_priorities_are_listed_once_without_velvets_three() {
        let mut idx = starred_index(SortMode::Date);
        assert_eq!(own_priorities(&idx), Vec::<String>::new());
        // 9 is completed; 5 is deleted here.
        for (n, p) in [
            (1, "someday"),
            (2, "H"),
            (3, "later"),
            (4, "later"),
            (5, "gone"),
            (9, "Now"),
        ] {
            let t = idx.tasks.get_mut(&TaskId(u(n))).unwrap();
            t.priority = Some(p.into());
        }
        idx.tasks.get_mut(&TaskId(u(5))).unwrap().status = TaskStatus::Deleted;
        assert_eq!(own_priorities(&idx), ["later", "Now", "someday"]);
    }

    /// Titles, tags, priorities and lists without an order. What differs only
    /// in case keeps my order.
    #[test]
    fn accents_dont_count_in_alphabetical_order() {
        let sorted = ["apple", "Apple", "Banana", "éclair", "Émile", "Zebra"];
        // In my order: Zebra, Émile, apple, éclair, Banana, Apple.
        let tasks = [5, 4, 0, 3, 2, 1].iter().enumerate().map(|(n, i)| {
            let mut t = task(n as u128, sorted[*i], named("L"));
            t.order = Some(format!("{n}"));
            t.starred_at = Some(ts(10 - n as i64));
            t.tags = vec![sorted[*i].into()];
            t.priority = Some(sorted[*i].into());
            t
        });
        let sort = MetaRecord {
            starred_sort: SortMode::Title,
            ..meta()
        };
        let mut idx = build(
            tasks.collect(),
            vec![sorted_list(SortMode::Title)],
            Some(sort),
        );
        let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
        assert_eq!(titles(&v), sorted);
        assert_eq!(starred_titles(&starred(&idx, td(), nn())), sorted);

        // Here capitals go first.
        let sorted = ["Apple", "apple", "Banana", "éclair", "Émile", "Zebra"];
        let names: Vec<_> = tags(&idx).into_iter().map(|t| t.name).collect();
        assert_eq!(names, sorted);
        assert_eq!(own_priorities(&idx), sorted);

        for (t, name) in idx.tasks.values_mut().zip(&sorted[1..]) {
            t.list = named(name);
        }
        let lists: Vec<_> = lists(&idx, td(), nn())
            .into_iter()
            .map(|l| l.name)
            .filter(|n| n != "My Tasks" && n != "L")
            .collect();
        assert_eq!(lists, sorted[1..]);
    }

    #[test]
    fn starred_sorted_by_title_ignoring_case() {
        let v = starred(&starred_index(SortMode::Title), td(), nn());
        assert_eq!(starred_titles(&v), ["Apple", "banana", "cherry", "date"]);
        assert_eq!(starred_heads(&v), [None, None, None, None]);
    }

    /// The flat view the apps show today follows the sort too.
    #[test]
    fn starred_view_follows_the_sort() {
        let v = starred_view(&starred_index(SortMode::Title), td(), nn());
        let t: Vec<_> = v.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(t, ["Apple", "banana", "cherry", "date"]);
    }

    /// Starred has no order across lists: a stored `my_order` reads as the default.
    #[test]
    fn starred_my_order_reads_as_recently() {
        let v = starred(&starred_index(SortMode::MyOrder), td(), nn());
        assert_eq!(v.sort, SortMode::StarredRecently);
        assert_eq!(starred_titles(&v), ["date", "cherry", "Apple", "banana"]);
    }

    #[test]
    fn heading_labels() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let l = |h: Heading| heading_label(&h, today);
        assert_eq!(l(Heading::Past), "Past");
        assert_eq!(l(Heading::Today), "Today");
        assert_eq!(l(Heading::Tomorrow), "Tomorrow");
        assert_eq!(l(Heading::NoDate), "No date");
        assert_eq!(l(Heading::NoDeadline), "No deadline");
        let on = |y, m, d| Heading::On(NaiveDate::from_ymd_opt(y, m, d).unwrap());
        assert_eq!(l(on(2026, 12, 19)), "Sat, Dec 19");
        assert_eq!(l(on(2027, 1, 2)), "Sat, Jan 2, 2027");
        let p = |v: &str| l(Heading::Priority(Some(v.into())));
        assert_eq!([p("H"), p("M"), p("L")], ["High", "Medium", "Low"]);
        assert_eq!(p("later"), "later");
        assert_eq!(l(Heading::Priority(None)), "No priority");
    }

    #[test]
    fn subtasks_stay_nested_in_my_order_under_every_sort_mode() {
        let mk = |n: u128, title: &str, order: &str, parent: Option<u128>| {
            let mut t = task(n, title, named("L"));
            t.order = Some(order.into());
            t.parent = parent.map(|p| TaskId(u(p)));
            t
        };
        for mode in [
            SortMode::MyOrder,
            SortMode::Date,
            SortMode::Deadline,
            SortMode::Title,
            SortMode::StarredRecently,
            SortMode::Priority,
        ] {
            let mut r = list_rec(100, "L", None);
            r.sort = mode;
            let idx = build(
                vec![
                    mk(1, "parent", "a", None),
                    mk(2, "z-sub", "a", Some(1)),
                    mk(3, "a-sub", "b", Some(1)),
                ],
                vec![r],
                None,
            );
            let v = list_view(&idx, &named("L"), td(), nn()).unwrap();
            assert_eq!(titles(&v), vec!["parent"], "{mode:?}");
            let subs: Vec<_> = v.open[0]
                .subtasks
                .iter()
                .map(|t| t.title.as_str())
                .collect();
            assert_eq!(subs, vec!["z-sub", "a-sub"], "{mode:?}");
            assert_eq!(v.list.open_count, 3, "{mode:?}");
        }
    }

    #[test]
    fn deadline_only_task_never_reminds_over_a_long_window() {
        let mut t = task(1, "due", ListKey::MyTasks);
        t.deadline = Some(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap());
        let idx = Index::from_records([(t.id.0, Record::Task(t))], Los_Angeles);
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        let from = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let to = from + Duration::days(30);
        assert!(reminders(&idx, from, to, nine).is_empty());
        assert!(reminders(&idx, from, to, None).is_empty());
    }

    #[test]
    fn reminders_fire_at_the_index_zone_local_time() {
        // The same all-day task fires at 09:00 local in whichever zone the index uses.
        let mk = |tz: Tz| {
            let mut t = task(1, "x", ListKey::MyTasks);
            t.when = Some(When::AllDay(date(10)));
            Index::from_records([(t.id.0, Record::Task(t))], tz)
        };
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        let from = Utc.with_ymd_and_hms(2026, 12, 9, 0, 0, 0).unwrap();
        let to = from + Duration::days(3);
        let la = reminders(&mk(Los_Angeles), from, to, nine);
        let tokyo = reminders(&mk(chrono_tz::Asia::Tokyo), from, to, nine);
        assert_eq!(
            la[0].fire_at,
            Utc.with_ymd_and_hms(2026, 12, 10, 17, 0, 0).unwrap()
        );
        assert_eq!(
            tokyo[0].fire_at,
            Utc.with_ymd_and_hms(2026, 12, 10, 0, 0, 0).unwrap()
        );
    }

    fn daily() -> RepeatRule {
        RepeatRule {
            freq: Freq::Daily,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEnd::Never,
        }
    }

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    /// A day far ahead, so a repeat's next date doesn't depend on the clock.
    fn far(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2099, 12, d).unwrap()
    }

    /// A later instance (the second) of a repeating task, dated `date(10)`.
    fn later_instance(iter: Option<&str>, count: u32) -> Index {
        let mut t = task(2, "water", ListKey::MyTasks);
        t.iter = iter.map(String::from);
        t.iter_count = count;
        t.when = Some(When::AllDay(date(10)));
        build(vec![t], vec![], None)
    }

    fn open_count(idx: &Index, today: NaiveDate) -> usize {
        list_view(idx, &ListKey::MyTasks, today, nn())
            .unwrap()
            .open
            .len()
    }

    #[test]
    fn overdue_once_the_time_or_the_day_has_passed() {
        let at = |h, m| Utc.with_ymd_and_hms(2026, 12, 10, h, m, 0).unwrap();
        let is = |when: When, now: DateTime<Utc>, status| {
            let mut t = task(1, "x", ListKey::MyTasks);
            t.when = Some(when);
            t.status = status;
            let idx = build(vec![t], vec![], None);
            super::task(&idx, TaskId(u(1)), now.date_naive(), now)
                .unwrap()
                .overdue
        };
        let open = TaskStatus::Open;
        assert!(!is(When::At(at(20, 0)), at(19, 59), open));
        assert!(is(When::At(at(20, 0)), at(20, 0), open));
        assert!(!is(When::AllDay(date(10)), at(23, 59), open));
        assert!(is(When::AllDay(date(9)), at(0, 0), open));
        assert!(!is(When::At(at(20, 0)), at(21, 0), TaskStatus::Completed));
    }

    #[test]
    fn next_change_is_the_next_time_to_pass() {
        let at = |h| Utc.with_ymd_and_hms(2026, 12, 10, h, 0, 0).unwrap();
        let timed = |n, h| {
            let mut t = task(n, "x", ListKey::MyTasks);
            t.when = Some(When::At(at(h)));
            t
        };
        let mut waits = task(3, "waits", ListKey::MyTasks);
        waits.wait = Some(at(17));
        let mut done = timed(4, 13);
        done.status = TaskStatus::Completed;
        let mut day = task(5, "day", ListKey::MyTasks);
        day.when = Some(When::AllDay(date(11)));
        let idx = build(
            vec![timed(1, 15), timed(2, 20), waits, done, day],
            vec![],
            None,
        );
        assert_eq!(next_change(&idx, at(12)), Some(at(15)));
        assert_eq!(next_change(&idx, at(15)), Some(at(17)));
        assert_eq!(next_change(&idx, at(17)), Some(at(20)));
        assert_eq!(next_change(&idx, at(20)), None);
    }

    #[test]
    fn a_missed_repeat_counts_as_its_current_occurrence() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let daily = |n, title: &str, when| {
            let mut t = task(n, title, named("L"));
            t.iter = Some("FREQ=DAILY".into());
            t.when = Some(when);
            t.starred_at = Some(ts(n as i64));
            t
        };
        let mut plain = task(3, "plain", named("L"));
        plain.when = Some(When::AllDay(date(16)));
        let mut list = list_rec(100, "L", None);
        list.sort = SortMode::Date;
        let missed = daily(1, "timed", When::At(at(16, 20)));
        let all_day = daily(2, "all day", When::AllDay(date(17)));
        let idx = build(vec![missed, all_day, plain], vec![list], None);

        // Sorted, grouped and dated as of today.
        let v = list_view(&idx, &named("L"), date(19), at(19, 12)).unwrap();
        assert_eq!(titles(&v), ["plain", "all day", "timed"]);
        let headings: Vec<_> = v.open.iter().map(|n| n.heading.clone()).collect();
        assert_eq!(headings, [Some(Heading::Past), Some(Heading::Today), None]);
        let overdue: Vec<_> = v.open.iter().map(|n| n.task.overdue).collect();
        assert_eq!(overdue, [true, false, false]);
        let today = Some(When::At(at(19, 20)));
        assert_eq!(v.open[2].task.when, today);
        let starred = starred_view(&idx, date(19), at(19, 12));
        assert!(starred.iter().any(|t| t.when == today));
        assert_eq!(
            super::task(&idx, TaskId(u(1)), date(19), at(19, 12))
                .unwrap()
                .when,
            today
        );

        // Red from its time today, when the lists redraw.
        assert_eq!(next_change(&idx, at(19, 12)), Some(at(19, 20)));
        let late = super::task(&idx, TaskId(u(1)), date(19), at(19, 20)).unwrap();
        assert!(late.overdue);
    }

    fn nagged(n: u128, when: When) -> TaskRecord {
        let mut t = task(n, "t", ListKey::MyTasks);
        t.when = Some(when);
        t.nag = Some(15);
        t
    }

    fn nags_of(t: TaskRecord, now: DateTime<Utc>) -> Vec<Nag> {
        let idx = build(vec![t], vec![], None);
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        nagging(&idx, now, now + Duration::days(7), nine)
    }

    #[test]
    fn a_nagging_task_reminds_until_done_however_overdue() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let t = nagged(1, When::At(at(1, 20)));
        let want = Nag {
            task: t.id,
            title: "t".into(),
            fire_at: at(1, 20),
            start: at(1, 20),
            every: 15,
            until: None,
            all_day: false,
        };
        // Weeks late, and up to a week ahead.
        assert_eq!(nags_of(t.clone(), at(29, 12)), vec![want.clone()]);
        assert_eq!(nags_of(t.clone(), at(1, 12)), vec![want]);
        let early = Utc.with_ymd_and_hms(2026, 11, 20, 12, 0, 0).unwrap();
        assert_eq!(nags_of(t.clone(), early), vec![]);

        for status in [TaskStatus::Completed, TaskStatus::Deleted] {
            let gone = TaskRecord {
                status,
                ..t.clone()
            };
            assert_eq!(nags_of(gone, at(2, 12)), vec![]);
        }
        let off = TaskRecord {
            nag: None,
            ..t.clone()
        };
        assert_eq!(nags_of(off, at(2, 12)), vec![]);
        let dateless = TaskRecord { when: None, ..t };
        assert_eq!(nags_of(dateless, at(2, 12)), vec![]);
    }

    #[test]
    fn a_date_only_task_nags_from_the_reminder_time_and_not_with_it_off() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let t = nagged(1, When::AllDay(date(16)));
        let n = nags_of(t.clone(), at(18, 12));
        assert_eq!((n[0].start, n[0].all_day), (at(16, 9), true));
        let idx = build(vec![t], vec![], None);
        assert_eq!(nagging(&idx, at(18, 12), at(25, 12), None), vec![]);
    }

    #[test]
    fn a_waiting_task_nags_from_the_end_of_its_wait() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let mut t = nagged(1, When::At(at(16, 9)));
        t.wait = Some(at(17, 8));
        let n = nags_of(t.clone(), at(16, 12));
        assert_eq!((n[0].fire_at, n[0].start), (at(16, 9), at(17, 8)));
        // A subtask waits with its parent.
        let mut parent = task(2, "p", ListKey::MyTasks);
        parent.wait = Some(at(18, 8));
        t.parent = Some(parent.id);
        let idx = build(vec![t, parent], vec![], None);
        assert_eq!(
            nagging(&idx, at(16, 12), at(23, 12), None)[0].start,
            at(18, 8)
        );
    }

    #[test]
    fn a_missed_repeat_nags_until_midnight_then_from_its_time() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let mut t = nagged(1, When::At(at(16, 21)));
        t.iter = Some("FREQ=DAILY".into());
        let times = |t: &TaskRecord, now| {
            let n = nags_of(t.clone(), now);
            assert_eq!(n.len(), 1);
            (n[0].start, n[0].until)
        };
        assert_eq!(times(&t, at(16, 22)), (at(16, 21), Some(at(17, 0))));
        assert_eq!(times(&t, at(17, 0)), (at(17, 21), Some(at(18, 0))));
        // Not started yet: the end is its own occurrence's.
        assert_eq!(times(&t, at(14, 12)), (at(16, 21), Some(at(17, 0))));
        // Weekly: until the next one's day. Yearly on 29 February: years ahead.
        t.iter = Some("FREQ=WEEKLY".into());
        assert_eq!(times(&t, at(17, 9)), (at(16, 21), Some(at(23, 0))));
        t.iter = Some("FREQ=YEARLY".into());
        let leap = |y| Utc.with_ymd_and_hms(y, 2, 29, 0, 0, 0).unwrap();
        t.when = Some(When::At(leap(2024) + Duration::hours(21)));
        assert_eq!(times(&t, at(17, 9)).1, Some(leap(2028)));
        // The last occurrence, and one that waits to be done: until done.
        t.when = Some(When::At(at(16, 21)));
        t.iter = Some("FREQ=DAILY;COUNT=1".into());
        assert_eq!(times(&t, at(20, 9)), (at(16, 21), None));
        t.iter = Some("FREQ=DAILY".into());
        t.iter_type = Some("chained".into());
        assert_eq!(times(&t, at(20, 9)), (at(16, 21), None));
    }

    #[test]
    fn a_nagging_repeat_keeps_its_wall_time_over_clock_changes() {
        // Los Angeles: an hour less on 8 March 2026, one more on 1 November.
        let la = |m, d, h, mi| {
            Los_Angeles
                .with_ymd_and_hms(2026, m, d, h, mi, 0)
                .unwrap()
                .to_utc()
        };
        for (m, d) in [(3, 7), (10, 31)] {
            let mut t = nagged(1, When::At(la(m, d, 21, 0)));
            t.iter = Some("FREQ=DAILY".into());
            let idx = Index::from_records([(t.id.0, Record::Task(t))], Los_Angeles);
            let next = if m == 3 { (3, 8) } else { (11, 1) };
            let after = if m == 3 { (3, 9) } else { (11, 2) };
            let at = |now| {
                let n = nagging(&idx, now, now + Duration::days(7), None);
                (n[0].start, n[0].until.unwrap())
            };
            assert_eq!(
                at(la(m, d, 22, 0)),
                (la(m, d, 21, 0), la(next.0, next.1, 0, 0))
            );
            assert_eq!(
                at(la(next.0, next.1, 12, 0)),
                (la(next.0, next.1, 21, 0), la(after.0, after.1, 0, 0))
            );
        }
    }

    #[test]
    fn single_reminders_leave_out_what_a_nag_stands_for() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let mut repeat = nagged(1, When::At(at(16, 21)));
        repeat.iter = Some("FREQ=DAILY".into());
        let one = nagged(2, When::At(at(17, 13)));
        let mut plain = task(3, "plain", ListKey::MyTasks);
        plain.when = Some(When::At(at(17, 13)));
        let idx = build(vec![repeat, one, plain], vec![], None);
        let now = at(17, 12);
        let set = reminder_set(&idx, now, at(15, 12), at(20, 0), None);
        let nags: Vec<_> = set.nags.iter().map(|n| (n.task.0, n.start)).collect();
        assert_eq!(nags, [(u(2), at(17, 13)), (u(1), at(17, 21))]);
        // The later occurrences stay, in case nothing runs until then.
        let once: Vec<_> = set.once.iter().map(|r| (r.task.0, r.fire_at)).collect();
        assert_eq!(
            once,
            [(u(3), at(17, 13)), (u(1), at(18, 21)), (u(1), at(19, 21))]
        );
        // The plain list (the web's, the CLI's) has them all, and says so.
        let all = reminders(&idx, at(17, 0), at(18, 0), None);
        let all: Vec<_> = all.iter().map(|r| (r.task.0, r.nag)).collect();
        assert_eq!(all, [(u(2), Some(15)), (u(3), None), (u(1), Some(15))]);
    }

    #[test]
    fn every_occurrence_of_a_repeat_reminds() {
        let at = |d, h| Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap();
        let mut t = task(1, "water", ListKey::MyTasks);
        t.iter = Some("FREQ=DAILY".into());
        t.when = Some(When::At(at(16, 20)));
        let fire = |t: &TaskRecord, from, to| -> Vec<_> {
            let idx = build(vec![t.clone()], vec![], None);
            let nine = NaiveTime::from_hms_opt(9, 0, 0);
            reminders(&idx, from, to, nine)
                .iter()
                .map(|r| r.fire_at)
                .collect()
        };
        // Missed since the 16th; the window starts after its time on the 18th.
        let got = fire(&t, at(18, 21), at(21, 20));
        assert_eq!(got, [at(19, 20), at(20, 20)]);
        assert_eq!(fire(&t, at(16, 0), at(17, 0)), [at(16, 20)]);
        t.when = Some(When::AllDay(date(16)));
        assert_eq!(fire(&t, at(18, 0), at(20, 0)), [at(18, 9), at(19, 9)]);
        // Taskwarrior's wait moves along, so it doesn't hold them back.
        t.wait = Some(at(16, 8));
        assert_eq!(fire(&t, at(18, 0), at(19, 0)), [at(18, 9)]);
        t.iter = Some("FREQ=DAILY;COUNT=1".into());
        assert_eq!(fire(&t, at(16, 0), at(20, 0)), [at(16, 9)]);
    }

    #[test]
    fn every_instance_shows_whatever_its_date() {
        for count in [1, 2] {
            let idx = later_instance(Some("FREQ=DAILY;INTERVAL=1"), count);
            assert_eq!(open_count(&idx, date(5)), 1);
            assert_eq!(lists(&idx, date(5), nn())[0].open_count, 1);
        }
    }

    #[tokio::test]
    async fn successor_shows_at_once_in_the_same_place() {
        let mut s = crate::test_support::mem_store(Tz::UTC).await;
        let new = |title: &str, repeat| NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: Some(When::AllDay(far(3))),
            deadline: None,
            starred: true,
            repeat,
            nag: None,
            priority: None,
            tags: vec![],
        };
        s.add_task(new("below", None)).await.unwrap();
        let id = s.add_task(new("water", Some(daily()))).await.unwrap();
        s.add_task(new("above", None)).await.unwrap();
        let succ = s.complete(id).await.unwrap().unwrap();

        let v = list_view(s.index(), &ListKey::MyTasks, far(3), nn()).unwrap();
        assert_eq!(titles(&v), ["above", "water", "below"]);
        assert_eq!(v.open[1].task.id, succ);
        assert_eq!(v.open[1].task.when, Some(When::AllDay(far(4))));
        assert_eq!(v.list.open_count, 3);
        assert_eq!(lists(s.index(), far(3), nn())[0].open_count, 3);
        assert_eq!(starred_view(s.index(), far(3), nn()).len(), 3);
        assert_eq!(v.completed.len(), 1);
        assert_eq!(v.completed[0].next, Some(When::AllDay(far(4))));
    }

    #[tokio::test]
    async fn successor_reminds_on_its_day_whatever_day_the_window_starts() {
        let mut s = crate::test_support::mem_store(Tz::UTC).await;
        let id = s
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: "water".into(),
                details: String::new(),
                when: Some(When::AllDay(far(3))),
                deadline: None,
                starred: false,
                repeat: Some(daily()),
                nag: None,
                priority: None,
                tags: vec![],
            })
            .await
            .unwrap();
        s.complete(id).await.unwrap();
        let nine = NaiveTime::from_hms_opt(9, 0, 0);
        let at = |d: u32, h: u32| Utc.with_ymd_and_hms(2099, 12, d, h, 0, 0).unwrap();
        // The successor (4th, 9:00) reminds on time whatever day the window starts.
        assert_eq!(reminders(s.index(), at(3, 0), at(5, 0), nine).len(), 1);
        assert_eq!(reminders(s.index(), at(4, 0), at(5, 0), nine).len(), 1);
    }

    #[tokio::test]
    async fn successor_reminder_fires_on_time() {
        let mut s = crate::test_support::mem_store(Tz::UTC).await;
        let t = |d: u32, h: u32, m: u32| Utc.with_ymd_and_hms(2099, 6, d, h, m, 0).unwrap();
        let id = s
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: "pill".into(),
                details: String::new(),
                when: Some(When::At(t(1, 0, 15))),
                deadline: None,
                starred: false,
                repeat: Some(daily()),
                nag: None,
                priority: None,
                tags: vec![],
            })
            .await
            .unwrap();
        s.complete(id).await.unwrap();
        // The successor fires 2099-06-02 00:15; `from` is on the previous day.
        let r = reminders(s.index(), t(1, 23, 30), t(2, 12, 0), None);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].fire_at, t(2, 0, 15));
    }

    #[test]
    fn repeat_text_only_for_open_shorthand() {
        let mut t = task(1, "x", ListKey::MyTasks);
        t.iter = Some("every monday".into());
        let mut done = task(2, "y", ListKey::MyTasks);
        done.iter = Some("every monday".into());
        done.status = TaskStatus::Completed;
        let idx = build(vec![t, done], vec![], None);
        assert_eq!(
            super::task(&idx, TaskId(u(1)), td(), nn())
                .unwrap()
                .repeat_text
                .as_deref(),
            Some("every monday")
        );
        assert_eq!(
            super::task(&idx, TaskId(u(2)), td(), nn())
                .unwrap()
                .repeat_text,
            None
        );
    }

    #[test]
    fn all_tasks_in_list_order() {
        let idx = build(
            vec![
                task(1, "a", named("Beta")),
                task(2, "b", named("Alpha")),
                task(3, "c", ListKey::MyTasks),
            ],
            vec![
                list_rec(10, "Alpha", Some("b")),
                list_rec(11, "Beta", Some("a")),
            ],
            None,
        );
        // Requested out of order, with an unknown key and a duplicate.
        let keys = [
            named("alpha"),
            ListKey::MyTasks,
            named("Nope"),
            named("Beta"),
            named("ALPHA"),
        ];
        let v = all_tasks(&idx, &keys, td(), nn());
        let names: Vec<_> = v.iter().map(|l| l.list.name.as_str()).collect();
        assert_eq!(names, vec!["My Tasks", "Beta", "Alpha"]);
        assert_eq!(titles(&v[1]), vec!["a"]);
        assert!(all_tasks(&idx, &[], td(), nn()).is_empty());
    }

    #[test]
    fn future_wait_hidden_everywhere() {
        let now = ts(1_700_000_000);
        let mut t = task(1, "later", ListKey::MyTasks);
        t.wait = Some(now + Duration::days(1));
        t.starred_at = Some(ts(1_600_000_000));
        t.when = Some(When::At(now + Duration::hours(2)));
        let idx = build(vec![t, task(2, "now", ListKey::MyTasks)], vec![], None);
        let day = now.date_naive();
        assert_eq!(
            titles(&list_view(&idx, &ListKey::MyTasks, day, now).unwrap()),
            vec!["now"]
        );
        let all = all_tasks(&idx, &[ListKey::MyTasks], day, now);
        assert_eq!(titles(&all[0]), vec!["now"]);
        assert!(starred_view(&idx, day, now).is_empty());
        assert_eq!(lists(&idx, day, now)[0].open_count, 1);
        // No reminder while the task waits, though its fire time is in the window.
        let r = reminders(&idx, now, now + Duration::hours(3), None);
        assert!(r.is_empty());
        // Opening by id still works.
        assert_eq!(
            super::task(&idx, TaskId(u(1)), td(), nn()).unwrap().title,
            "later"
        );
    }

    #[test]
    fn past_wait_shown_and_wait_equal_to_now_counts_as_passed() {
        let now = ts(1_700_000_000);
        let mut a = task(1, "yesterday", ListKey::MyTasks);
        a.wait = Some(now - Duration::days(1));
        a.starred_at = Some(ts(1_600_000_000));
        a.when = Some(When::At(now + Duration::hours(2)));
        let mut b = task(2, "exact", ListKey::MyTasks);
        b.wait = Some(now);
        let idx = build(vec![a, b], vec![], None);
        let day = now.date_naive();
        let v = list_view(&idx, &ListKey::MyTasks, day, now).unwrap();
        assert_eq!(v.open.len(), 2);
        assert_eq!(lists(&idx, day, now)[0].open_count, 2);
        assert_eq!(starred_view(&idx, day, now).len(), 1);
        assert_eq!(
            reminders(&idx, now, now + Duration::hours(3), None).len(),
            1
        );
    }

    #[test]
    fn waiting_parent_hides_its_subtasks() {
        let now = ts(1_700_000_000);
        let mut p = task(1, "parent", ListKey::MyTasks);
        p.wait = Some(now + Duration::days(1));
        p.starred_at = Some(ts(1_600_000_000));
        let mut c = task(2, "child", ListKey::MyTasks);
        c.parent = Some(TaskId(u(1)));
        c.starred_at = Some(ts(1_600_000_000));
        c.when = Some(When::At(now + Duration::hours(2)));
        let idx = build(vec![p, c, task(3, "other", ListKey::MyTasks)], vec![], None);
        let day = now.date_naive();
        let v = list_view(&idx, &ListKey::MyTasks, day, now).unwrap();
        assert_eq!(titles(&v), vec!["other"]);
        assert_eq!(v.list.open_count, 1);
        assert_eq!(lists(&idx, day, now)[0].open_count, 1);
        assert!(starred_view(&idx, day, now).is_empty());
        assert!(reminders(&idx, now, now + Duration::hours(3), None).is_empty());
        // Once the parent's wait passes, the child is back.
        let later = now + Duration::days(2);
        assert_eq!(lists(&idx, day, later)[0].open_count, 3);
    }
}
