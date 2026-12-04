//! Shared vocabulary: domain types, view models and commands.

use chrono::{DateTime, NaiveDate, Utc, Weekday};
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct TaskId(pub Uuid);

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.hyphenated())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum ListKey {
    MyTasks,
    Named(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum SortMode {
    MyOrder,
    Date,
    Deadline,
    StarredRecently,
    Title,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum When {
    AllDay(NaiveDate),
    At(DateTime<Utc>),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum MonthlyBy {
    DayOfMonth(u8),
    /// `n` in 1..=4 or -1 (last).
    NthWeekday {
        n: i8,
        weekday: Weekday,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum RepeatEnd {
    Never,
    On(NaiveDate),
    After(u32),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct RepeatRule {
    pub freq: Freq,
    pub interval: u32,
    pub weekdays: Vec<Weekday>,
    pub monthly: Option<MonthlyBy>,
    pub end: RepeatEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum TaskStatus {
    Open,
    Completed,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct TaskRecord {
    pub id: TaskId,
    pub title: String,
    pub details: String,
    pub list: ListKey,
    pub parent: Option<TaskId>,
    pub order: Option<String>,
    pub when: Option<When>,
    /// Date-only; never repeats and never reminds.
    pub deadline: Option<NaiveDate>,
    pub starred_at: Option<DateTime<Utc>>,
    pub status: TaskStatus,
    pub repeat: Option<RepeatRule>,
    /// 1 when absent.
    pub repeat_count: u32,
    pub entry: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub completed_with: Option<TaskId>,
    /// The repeating task this one was spawned from.
    pub prev: Option<TaskId>,
    pub google_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ListRecord {
    pub uuid: Uuid,
    pub name: String,
    pub order: Option<String>,
    pub sort: SortMode,
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct MetaRecord {
    pub schema: u32,
    pub my_tasks_name: Option<String>,
    pub my_tasks_order: Option<String>,
    pub my_tasks_sort: SortMode,
}

impl Default for MetaRecord {
    fn default() -> Self {
        MetaRecord {
            schema: 2,
            my_tasks_name: None,
            my_tasks_order: None,
            my_tasks_sort: SortMode::MyOrder,
        }
    }
}

// ---- view models ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ListSummary {
    pub key: ListKey,
    pub name: String,
    pub sort: SortMode,
    pub open_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct TaskItem {
    pub id: TaskId,
    pub title: String,
    pub details: String,
    pub list: ListKey,
    pub parent: Option<TaskId>,
    pub when: Option<When>,
    pub deadline: Option<NaiveDate>,
    pub starred: bool,
    pub completed: bool,
    pub completed_at: Option<DateTime<Utc>>,
    pub repeat: Option<RepeatRule>,
    /// On a completed repeating task: the date of its successor while that is open.
    pub next: Option<When>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct TaskNode {
    pub task: TaskItem,
    pub subtasks: Vec<TaskItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ListView {
    pub list: ListSummary,
    pub open: Vec<TaskNode>,
    pub completed: Vec<TaskItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct Reminder {
    pub task: TaskId,
    pub title: String,
    pub fire_at: DateTime<Utc>,
    pub all_day: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ImportReport {
    pub lists_created: usize,
    pub tasks_created: usize,
    pub tasks_updated: usize,
    pub skipped: usize,
}

// ---- commands ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct NewTask {
    pub list: ListKey,
    pub parent: Option<TaskId>,
    pub title: String,
    pub details: String,
    pub when: Option<When>,
    pub deadline: Option<NaiveDate>,
    pub starred: bool,
    pub repeat: Option<RepeatRule>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct TaskPatch {
    pub title: Option<String>,
    pub details: Option<String>,
    pub when: Option<Option<When>>,
    pub deadline: Option<Option<NaiveDate>>,
    pub starred: Option<bool>,
    pub repeat: Option<Option<RepeatRule>>,
}

/// `after == None` means first position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct MoveTo {
    pub list: ListKey,
    pub parent: Option<TaskId>,
    pub after: Option<TaskId>,
}
