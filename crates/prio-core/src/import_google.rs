//! Google Tasks import (spec 7.3): Takeout `Tasks.json` and Google Tasks API dumps.
//!
//! Idempotent: every task and imported list has a uuid derived from its Google
//! id, so re-importing updates in place. The whole import is one commit.

use crate::error::{PrioError, Result};
use crate::index::Index;
use crate::keys::PRIO_NAMESPACE;
use crate::model::*;
use crate::order::key_between;
use crate::record::{write_list_fields, write_task_fields};
use crate::store::Store;
use crate::views;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use taskchampion::storage::Storage;
use taskchampion::{Operations, TaskData};
use uuid::Uuid;

const MAX_NAME_CHARS: usize = 200;

#[derive(Deserialize)]
struct GFile {
    /// Required: a JSON object without `items` is not a Google Tasks export (an empty array is a valid, empty one).
    items: Vec<GList>,
}

#[derive(Deserialize)]
struct GList {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    items: Vec<GTask>,
}

#[derive(Deserialize)]
struct GTask {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    completed: Option<String>,
    #[serde(default)]
    updated: Option<String>,
    #[serde(default)]
    created: Option<String>,
    #[serde(default)]
    starred: Option<bool>,
    #[serde(default)]
    star_time: Option<String>,
    #[serde(default)]
    scheduled_time: Option<Vec<GSchedule>>,
    #[serde(default)]
    due: Option<String>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    position: Option<String>,
    #[serde(default)]
    deleted: Option<bool>,
}

#[derive(Deserialize)]
struct GSchedule {
    #[serde(default)]
    current: bool,
    start: String,
}

fn bad(msg: String) -> PrioError {
    PrioError::InvalidInput(msg)
}

/// RFC3339 with or without fractional seconds; returns the instant truncated
/// to whole seconds (what Prio stores) and whether the fractional part was zero.
fn parse_ts(s: &str, what: &str, id: &str) -> Result<(DateTime<Utc>, bool)> {
    let t = DateTime::parse_from_rfc3339(s.trim())
        .map_err(|e| bad(format!("task {id}: bad {what} {s:?}: {e}")))?
        .with_timezone(&Utc);
    let whole = DateTime::from_timestamp(t.timestamp(), 0).unwrap_or(t);
    Ok((whole, t.timestamp_subsec_nanos() == 0))
}

/// All-day iff the UTC time is exactly midnight.
fn to_when(s: &str, what: &str, id: &str) -> Result<When> {
    let (t, whole) = parse_ts(s, what, id)?;
    let midnight = t.time() == chrono::NaiveTime::MIN;
    Ok(if midnight && whole {
        When::AllDay(t.date_naive())
    } else {
        When::At(t)
    })
}

fn when_instant(d: &When) -> DateTime<Utc> {
    match d {
        When::AllDay(day) => day.and_time(chrono::NaiveTime::MIN).and_utc(),
        When::At(t) => *t,
    }
}

/// One non-deleted task, validated and ready to be written.
struct Prep<'a> {
    g: &'a GTask,
    list: usize,
    uuid: Uuid,
    when: Option<When>,
    status: TaskStatus,
    starred_time: Option<DateTime<Utc>>,
    completed: Option<DateTime<Utc>>,
    updated: Option<DateTime<Utc>>,
    created: Option<DateTime<Utc>>,
    parent: Option<usize>,
    order: String,
}

fn google_uuid(id: &str) -> Uuid {
    Uuid::new_v5(&PRIO_NAMESPACE, format!("google:{id}").as_bytes())
}

fn list_uuid(id: &str) -> Uuid {
    Uuid::new_v5(&PRIO_NAMESPACE, format!("google-list:{id}").as_bytes())
}

fn prepare<'a>(file: &'a GFile, report: &mut ImportReport) -> Result<Vec<Prep<'a>>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (li, list) in file.items.iter().enumerate() {
        for g in &list.items {
            if g.deleted == Some(true) {
                report.skipped += 1;
                continue;
            }
            if !seen.insert(g.id.as_str()) {
                // The same Google task twice in one file: the first one wins.
                report.skipped += 1;
                continue;
            }
            let id = g.id.as_str();
            let ts = |v: &Option<String>, what: &str| -> Result<Option<DateTime<Utc>>> {
                v.as_deref()
                    .map(|s| parse_ts(s, what, id).map(|p| p.0))
                    .transpose()
            };
            let status = match g.status.as_deref() {
                None | Some("needsAction") => TaskStatus::Open,
                Some("completed") => TaskStatus::Completed,
                Some(other) => return Err(bad(format!("task {id}: unknown status {other:?}"))),
            };
            let current = g.scheduled_time.iter().flatten().rfind(|s| s.current);
            let when = match (current, &g.due) {
                (Some(s), _) => Some(to_when(&s.start, "scheduled_time", id)?),
                (None, Some(d)) => Some(to_when(d, "due", id)?),
                (None, None) => None,
            };
            out.push(Prep {
                g,
                list: li,
                uuid: google_uuid(id),
                when,
                status,
                starred_time: ts(&g.star_time, "star_time")?,
                completed: ts(&g.completed, "completed")?,
                updated: ts(&g.updated, "updated")?,
                created: ts(&g.created, "created")?,
                parent: None,
                order: String::new(),
            });
        }
    }
    Ok(out)
}

/// A parent is kept only when it is in the import, in the same list, and not a
/// subtask itself; everything else becomes top-level.
fn resolve_parents(preps: &mut [Prep]) {
    let by_id: HashMap<&str, usize> = preps
        .iter()
        .enumerate()
        .map(|(i, p)| (p.g.id.as_str(), i))
        .collect();
    let level1: Vec<Option<usize>> = preps
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let parent = *by_id.get(p.g.parent.as_deref()?)?;
            (parent != i && preps[parent].list == p.list).then_some(parent)
        })
        .collect();
    for (i, p) in preps.iter_mut().enumerate() {
        p.parent = level1[i].filter(|&parent| level1[parent].is_none());
    }
}

fn fallback_cmp(a: &Prep, b: &Prep) -> Ordering {
    let da = a.when.as_ref().map(when_instant);
    let db = b.when.as_ref().map(when_instant);
    match (da, db) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
    .then_with(|| a.g.title.cmp(&b.g.title))
    .then_with(|| a.g.id.cmp(&b.g.id))
}

/// `n` increasing keys, spread so their length stays logarithmic.
fn spread_keys(n: usize) -> Vec<String> {
    fn fill(slice: &mut [String], lo: Option<&str>, hi: Option<&str>) {
        if slice.is_empty() {
            return;
        }
        let mid = slice.len() / 2;
        let key = key_between(lo, hi);
        let (left, rest) = slice.split_at_mut(mid);
        rest[0] = key.clone();
        fill(left, lo, Some(&key));
        fill(&mut rest[1..], Some(&key), hi);
    }
    let mut keys = vec![String::new(); n];
    fill(&mut keys, None, None);
    keys
}

/// Assigns `order` per (list, parent): ascending `position` first, then the
/// rest by date (undated last), title and Google id.
fn assign_orders(preps: &mut [Prep]) {
    let mut groups: HashMap<(usize, Option<usize>), Vec<usize>> = HashMap::new();
    for (i, p) in preps.iter().enumerate() {
        groups.entry((p.list, p.parent)).or_default().push(i);
    }
    for mut members in groups.into_values() {
        members.sort_by(|&a, &b| {
            let (pa, pb) = (&preps[a], &preps[b]);
            match (&pa.g.position, &pb.g.position) {
                (Some(x), Some(y)) => x.cmp(y).then_with(|| pa.g.id.cmp(&pb.g.id)),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => fallback_cmp(pa, pb),
            }
        });
        for (idx, key) in members.iter().copied().zip(spread_keys(members.len())) {
            preps[idx].order = key;
        }
    }
}

fn clip_name(name: &str, suffix: &str) -> String {
    let keep = MAX_NAME_CHARS.saturating_sub(suffix.chars().count());
    let head: String = name.chars().take(keep).collect();
    format!("{}{suffix}", head.trim_end())
}

impl<S: Storage> Store<S> {
    /// Imports a Takeout or Google Tasks API dump. See the module docs.
    pub async fn import_google(&mut self, json: &str) -> Result<ImportReport> {
        let file: GFile = serde_json::from_str(json).map_err(|e| bad(e.to_string()))?;
        let mut report = ImportReport {
            lists_created: 0,
            tasks_created: 0,
            tasks_updated: 0,
            skipped: 0,
        };
        let mut preps = prepare(&file, &mut report)?;
        resolve_parents(&mut preps);
        assign_orders(&mut preps);

        let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap_or_else(Utc::now);
        let mut ops = self.begin();
        let index = self.index().clone();
        let tz = index.tz;
        let keys = self
            .plan_lists(&index, &file, &mut ops, &mut report)
            .await?;

        for p in &preps {
            let list = keys[p.list].clone();
            let parent = p.parent.map(|i| TaskId(preps[i].uuid));
            let id = TaskId(p.uuid);
            let prev = index.task(id);
            let starred_at = (p.g.starred == Some(true)).then(|| {
                p.starred_time
                    .or(prev.and_then(|t| t.starred_at))
                    .unwrap_or(now)
            });
            let completed_at = (p.status == TaskStatus::Completed).then(|| {
                p.completed
                    .or(p.updated)
                    .or(prev.and_then(|t| t.completed_at))
                    .unwrap_or(now)
            });
            let mut rec = match prev {
                Some(t) => t.clone(),
                None => TaskRecord {
                    id,
                    title: String::new(),
                    details: String::new(),
                    list: list.clone(),
                    parent: None,
                    order: None,
                    when: None,
                    deadline: None,
                    starred_at: None,
                    status: TaskStatus::Open,
                    repeat: None,
                    repeat_count: 1,
                    entry: Some(p.created.unwrap_or(now)),
                    completed_at: None,
                    completed_with: None,
                    prev: None,
                    google_id: None,
                },
            };
            rec.title = p.g.title.clone().unwrap_or_default();
            rec.details = p.g.notes.clone().unwrap_or_default();
            rec.list = list;
            rec.parent = parent;
            rec.order = Some(p.order.clone());
            rec.when = p.when.clone();
            rec.starred_at = starred_at;
            rec.status = p.status;
            rec.completed_at = completed_at;
            rec.google_id = Some(p.g.id.clone());

            match prev {
                None => {
                    let mut data = TaskData::create(p.uuid, &mut ops);
                    write_task_fields(&mut data, &rec, None, tz, &mut ops);
                    report.tasks_created += 1;
                }
                Some(prev) => {
                    let mut data = self
                        .load_data(p.uuid)
                        .await?
                        .ok_or_else(|| PrioError::Corrupt(format!("task {} vanished", p.uuid)))?;
                    let before = ops.len();
                    write_task_fields(&mut data, &rec, Some(prev), tz, &mut ops);
                    if ops.len() > before {
                        report.tasks_updated += 1;
                    }
                }
            }
        }
        self.commit(ops).await?;
        Ok(report)
    }

    /// Maps every Google list to a `ListKey`, queueing record creation for new lists.
    async fn plan_lists(
        &mut self,
        index: &Index,
        file: &GFile,
        ops: &mut Operations,
        report: &mut ImportReport,
    ) -> Result<Vec<ListKey>> {
        let my_tasks = file
            .items
            .iter()
            .position(|l| {
                l.title
                    .as_deref()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("my tasks"))
            })
            .unwrap_or(0);
        let mut taken: HashSet<String> =
            views::lists(index, Utc::now().with_timezone(&index.tz).date_naive())
                .iter()
                .map(|l| l.name.trim().to_lowercase())
                .collect();
        let mut last_order: Option<String> = index
            .lists
            .values()
            .filter(|l| !l.deleted)
            .filter_map(|l| l.order.clone())
            .chain(index.meta.my_tasks_order.clone())
            .max();
        let mut keys = Vec::with_capacity(file.items.len());
        for (i, list) in file.items.iter().enumerate() {
            if i == my_tasks {
                keys.push(ListKey::MyTasks);
                continue;
            }
            let uuid = list_uuid(&list.id);
            let existing = index.lists.get(&uuid);
            if let Some(rec) = existing.filter(|r| !r.deleted && !r.name.trim().is_empty()) {
                keys.push(ListKey::Named(rec.name.trim().to_string()));
                continue;
            }
            let title = list.title.as_deref().map(str::trim).unwrap_or_default();
            let base = if title.is_empty() {
                "Untitled list"
            } else {
                title
            };
            let mut name = clip_name(base, "");
            let mut n = 2;
            while taken.contains(&name.to_lowercase()) {
                name = clip_name(base, &format!(" ({n})"));
                n += 1;
            }
            taken.insert(name.to_lowercase());
            let order = existing
                .and_then(|r| r.order.clone())
                .unwrap_or_else(|| key_between(last_order.as_deref(), None));
            last_order = last_order.max(Some(order.clone()));
            let rec = ListRecord {
                uuid,
                name: name.clone(),
                order: Some(order),
                sort: existing.map_or(SortMode::MyOrder, |r| r.sort),
                deleted: false,
            };
            match existing {
                Some(prev) => {
                    let mut data = self
                        .load_data(uuid)
                        .await?
                        .ok_or_else(|| PrioError::Corrupt(format!("list {uuid} vanished")))?;
                    write_list_fields(&mut data, &rec, Some(prev), ops);
                }
                None => {
                    let mut data = TaskData::create(uuid, ops);
                    write_list_fields(&mut data, &rec, None, ops);
                }
            }
            report.lists_created += 1;
            keys.push(ListKey::Named(name));
        }
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use crate::error::PrioError;
    use crate::keys::PRIO_NAMESPACE;
    use crate::model::*;
    use crate::test_support::mem_store;
    use crate::views;
    use chrono::{NaiveDate, TimeZone, Utc};
    use uuid::Uuid;

    const TAKEOUT: &str = include_str!("../tests/fixtures/google_takeout_small.json");
    const API: &str = include_str!("../tests/fixtures/google_api_small.json");
    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    fn tid(g: &str) -> TaskId {
        TaskId(Uuid::new_v5(
            &PRIO_NAMESPACE,
            format!("google:{g}").as_bytes(),
        ))
    }

    #[test]
    fn clip_name_trims_trailing_space() {
        let name = format!("{} tail", "a".repeat(195));
        let clipped = super::clip_name(&name, " (2)");
        assert_eq!(clipped, format!("{} (2)", "a".repeat(195)));
        assert_eq!(super::clip_name("abc ", ""), "abc");
    }

    #[tokio::test]
    async fn import_takeout_maps_fields() {
        let mut s = mem_store(TZ).await;
        let r = s.import_google(TAKEOUT).await.unwrap();
        assert_eq!(
            r,
            ImportReport {
                lists_created: 1,
                tasks_created: 5,
                tasks_updated: 0,
                skipped: 1
            }
        );
        let ix = s.index();
        assert_eq!(ix.tasks.len(), 5);
        assert!(ix.task(tid("t-deleted")).is_none());

        let n = ix.task(tid("t-notes")).unwrap();
        assert_eq!(n.title, "Water the ferns");
        assert_eq!(n.details, "Use the blue can.\nTwice a week.");
        assert_eq!(n.list, ListKey::MyTasks);
        assert_eq!(n.google_id.as_deref(), Some("t-notes"));
        assert_eq!(n.status, TaskStatus::Open);
        assert_eq!(n.parent, None);

        let st = ix.task(tid("t-star")).unwrap();
        assert_eq!(
            st.starred_at,
            Some(Utc.with_ymd_and_hms(2026, 1, 2, 7, 30, 15).unwrap())
        );

        let d = ix.task(tid("t-done")).unwrap();
        assert_eq!(d.status, TaskStatus::Completed);
        assert_eq!(
            d.completed_at,
            Some(Utc.with_ymd_and_hms(2026, 1, 3, 12, 0, 0).unwrap())
        );

        let ad = ix.task(tid("t-allday")).unwrap();
        assert_eq!(ad.list, ListKey::Named("Errands".into()));
        assert_eq!(
            ad.when,
            Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()))
        );
        let ti = ix.task(tid("t-timed")).unwrap();
        assert_eq!(
            ti.when,
            Some(When::At(
                Utc.with_ymd_and_hms(2026, 3, 9, 15, 30, 0).unwrap()
            ))
        );
        let list_uuid = Uuid::new_v5(&PRIO_NAMESPACE, b"google-list:list-errands");
        assert_eq!(ix.lists[&list_uuid].name, "Errands");
    }

    #[tokio::test]
    async fn import_api_preserves_subtasks_and_order() {
        let mut s = mem_store(TZ).await;
        // Only list in the file: it becomes My Tasks.
        s.import_google(API).await.unwrap();
        let ix = s.index();
        let get = |g: &str| ix.task(tid(g)).unwrap();
        assert_eq!(get("p-child-a").parent, Some(tid("p-parent")));
        assert_eq!(get("p-child-b").parent, Some(tid("p-parent")));
        assert_eq!(get("p-grandchild").parent, None, "subtask of a subtask");
        assert_eq!(get("p-orphan").parent, None, "missing parent");
        assert_eq!(get("p-parent").list, ListKey::MyTasks);
        assert_eq!(
            get("p-parent").when,
            Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 4, 1).unwrap()))
        );
        let ord = |g: &str| get(g).order.clone().unwrap();
        assert!(ord("p-child-a") < ord("p-child-b"));
        // top level by position: parent(1), grandchild(1 tie -> id), orphan(3), last(9)
        assert!(ord("p-parent") < ord("p-orphan"));
        assert!(ord("p-orphan") < ord("p-last"));
        // the view shows the subtasks under their parent
        let view = views::list_view(ix, &ListKey::MyTasks, crate::test_support::today()).unwrap();
        let parent = view
            .open
            .iter()
            .find(|n| n.task.id == tid("p-parent"))
            .unwrap();
        let subs: Vec<&str> = parent.subtasks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(subs, ["First step", "Second step"]);
    }

    #[tokio::test]
    async fn import_is_idempotent_and_atomic() {
        let mut s = mem_store(TZ).await;
        s.import_google(TAKEOUT).await.unwrap();
        let before = s.index().clone();
        let r = s.import_google(TAKEOUT).await.unwrap();
        assert_eq!(r.tasks_created, 0);
        assert_eq!(r.tasks_updated, 0);
        assert_eq!(r.lists_created, 0);
        assert_eq!(*s.index(), before);

        let edited = TAKEOUT.replace("Call the plumber", "Call the electrician");
        let r = s.import_google(&edited).await.unwrap();
        assert_eq!(r.tasks_updated, 1);
        assert_eq!(r.tasks_created, 0);
        assert_eq!(
            s.index().task(tid("t-star")).unwrap().title,
            "Call the electrician"
        );

        let before = s.index().clone();
        // Valid JSON that is not a takeout: no `items` at all.
        for not_takeout in ["{}", r#"{"kind":"tasks#taskLists"}"#, "[]", "null"] {
            let err = s.import_google(not_takeout).await.unwrap_err();
            assert!(
                matches!(err, PrioError::InvalidInput(_)),
                "{not_takeout}: {err:?}"
            );
        }
        // An explicit empty `items` is an empty takeout.
        let r = s.import_google(r#"{"items":[]}"#).await.unwrap();
        assert_eq!(
            (r.lists_created, r.tasks_created, r.tasks_updated, r.skipped),
            (0, 0, 0, 0)
        );
        let err = s.import_google("{ not json").await.unwrap_err();
        assert!(matches!(err, PrioError::InvalidInput(_)), "{err:?}");
        let err = s
            .import_google(r#"{"items":[{"id":"l","items":[{"id":"x","status":"bogus"}]}]}"#)
            .await
            .unwrap_err();
        assert!(matches!(err, PrioError::InvalidInput(_)), "{err:?}");
        assert_eq!(*s.index(), before);
    }

    #[tokio::test]
    async fn reimport_overwrites_google_fields_only() {
        let mut s = mem_store(TZ).await;
        s.import_google(TAKEOUT).await.unwrap();
        s.update_task(
            tid("t-notes"),
            TaskPatch {
                title: Some("Edited".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let r = s.import_google(TAKEOUT).await.unwrap();
        assert_eq!(r.tasks_updated, 1);
        assert_eq!(
            s.index().task(tid("t-notes")).unwrap().title,
            "Water the ferns"
        );
    }

    #[tokio::test]
    async fn non_google_fields_survive_a_reimport() {
        let mut s = mem_store(TZ).await;
        s.import_google(TAKEOUT).await.unwrap();
        let dl = NaiveDate::from_ymd_opt(2026, 4, 1).unwrap();
        s.update_task(
            tid("t-notes"),
            TaskPatch {
                deadline: Some(Some(dl)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let rule = RepeatRule {
            freq: Freq::Weekly,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEnd::Never,
        };
        s.update_task(
            tid("t-allday"),
            TaskPatch {
                repeat: Some(Some(rule.clone())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let before = s.index().clone();
        let r = s.import_google(TAKEOUT).await.unwrap();
        assert_eq!(
            (r.lists_created, r.tasks_created, r.tasks_updated),
            (0, 0, 0)
        );
        assert_eq!(*s.index(), before);
        assert_eq!(s.index().task(tid("t-notes")).unwrap().deadline, Some(dl));
        assert_eq!(s.index().task(tid("t-allday")).unwrap().repeat, Some(rule));
    }

    #[tokio::test]
    async fn starred_and_completed_fallbacks_are_kept_on_reimport() {
        let json = r#"{"items":[{"id":"l","title":"My Tasks","items":[
            {"id":"star-no-time","title":"s","status":"needsAction","starred":true},
            {"id":"not-starred","title":"n","status":"needsAction","starred":false,
             "star_time":"2026-01-02T07:30:15Z"},
            {"id":"done-updated","title":"u","status":"completed",
             "updated":"2026-02-01T10:00:00Z"},
            {"id":"done-bare","title":"b","status":"completed"}]}]}"#;
        let mut s = mem_store(TZ).await;
        s.import_google(json).await.unwrap();
        let ix = s.index().clone();
        let star = ix.task(tid("star-no-time")).unwrap().starred_at;
        let bare = ix.task(tid("done-bare")).unwrap().completed_at;
        // Without a star time the import time is used, and a task that is not starred stays so.
        assert!(star.is_some());
        assert_eq!(ix.task(tid("not-starred")).unwrap().starred_at, None);
        // Completion falls back to `updated`, then to the import time.
        assert_eq!(
            ix.task(tid("done-updated")).unwrap().completed_at,
            Some(Utc.with_ymd_and_hms(2026, 2, 1, 10, 0, 0).unwrap())
        );
        assert!(bare.is_some());
        // A re-import keeps those fallbacks instead of stamping a new time.
        let r = s.import_google(json).await.unwrap();
        assert_eq!(r.tasks_updated, 0);
        assert_eq!(*s.index(), ix);
        assert_eq!(
            s.index().task(tid("star-no-time")).unwrap().starred_at,
            star
        );
        assert_eq!(s.index().task(tid("done-bare")).unwrap().completed_at, bare);
    }

    #[tokio::test]
    async fn api_fixture_import_is_idempotent() {
        let mut s = mem_store(TZ).await;
        let first = s.import_google(API).await.unwrap();
        assert!(first.tasks_created > 0);
        let before = s.index().clone();
        let again = s.import_google(API).await.unwrap();
        assert_eq!(
            (
                again.lists_created,
                again.tasks_created,
                again.tasks_updated
            ),
            (0, 0, 0)
        );
        assert_eq!(*s.index(), before);
    }

    #[tokio::test]
    async fn a_bad_task_after_valid_ones_imports_nothing() {
        let mut s = mem_store(TZ).await;
        let before = s.index().clone();
        let ops = s.num_local_operations().await.unwrap();
        for bad in [
            r#"{"id":"x","title":"x","status":"bogus"}"#,
            r#"{"id":"x","title":"x","status":"needsAction","due":"not a date"}"#,
            r#"{"id":"x","title":"x","status":"completed","completed":"nope"}"#,
        ] {
            let json = format!(
                r#"{{"items":[{{"id":"a","title":"A","items":[
                {{"id":"ok1","title":"one","status":"needsAction"}},
                {{"id":"ok2","title":"two","status":"needsAction"}}]}},
                {{"id":"b","title":"B","items":[{bad}]}}]}}"#
            );
            let err = s.import_google(&json).await.unwrap_err();
            assert!(matches!(err, PrioError::InvalidInput(_)), "{err:?}");
            assert_eq!(*s.index(), before, "{bad}");
            assert_eq!(s.num_local_operations().await.unwrap(), ops, "{bad}");
        }
    }

    #[tokio::test]
    async fn list_identity_and_name_collisions() {
        let mut s = mem_store(TZ).await;
        s.create_list("errands").await.unwrap();
        s.import_google(TAKEOUT).await.unwrap();
        // collides case-insensitively with a different existing list
        let t = s.index().task(tid("t-allday")).unwrap();
        assert_eq!(t.list, ListKey::Named("Errands (2)".into()));
        // the user renames the imported list; re-import keeps the name, no suffix
        s.rename_list(&ListKey::Named("Errands (2)".into()), "Chores")
            .await
            .unwrap();
        let r = s.import_google(TAKEOUT).await.unwrap();
        assert_eq!(
            (r.lists_created, r.tasks_created, r.tasks_updated),
            (0, 0, 0)
        );
        assert_eq!(
            s.index().task(tid("t-allday")).unwrap().list,
            ListKey::Named("Chores".into())
        );
        let names: Vec<String> = views::lists(s.index(), crate::test_support::today())
            .into_iter()
            .map(|l| l.name)
            .collect();
        assert!(names.contains(&"Chores".to_string()) && names.contains(&"errands".to_string()));
        assert!(!names.iter().any(|n| n.starts_with("Errands")), "{names:?}");
    }

    #[tokio::test]
    async fn my_tasks_by_title_and_fallback_to_first() {
        let json = r#"{"items":[
            {"id":"a","title":"Other","items":[{"id":"1","title":"one","status":"needsAction"}]},
            {"id":"b","title":"My Tasks","items":[{"id":"2","title":"two","status":"needsAction"}]}]}"#;
        let mut s = mem_store(TZ).await;
        s.import_google(json).await.unwrap();
        assert_eq!(s.index().task(tid("2")).unwrap().list, ListKey::MyTasks);
        assert_eq!(
            s.index().task(tid("1")).unwrap().list,
            ListKey::Named("Other".into())
        );
        let json = json.replace("My Tasks", "Zed");
        let mut s = mem_store(TZ).await;
        s.import_google(&json).await.unwrap();
        assert_eq!(s.index().task(tid("1")).unwrap().list, ListKey::MyTasks);
    }

    #[tokio::test]
    async fn dates_status_and_order_without_position() {
        let json = r#"{"items":[{"id":"l","title":"My Tasks","items":[
          {"id":"c","title":"b-title","status":"needsAction","due":"2026-05-01T00:00:00.000Z"},
          {"id":"b","title":"a-title","status":"needsAction","due":"2026-05-01T00:00:00Z"},
          {"id":"u","title":"undated","status":"needsAction"},
          {"id":"e","title":"early","status":"needsAction","scheduled_time":[
              {"current":true,"start":"2026-04-01T00:00:00.000Z"},
              {"current":true,"start":"2026-04-02T10:00:00.500Z"}]},
          {"id":"f","title":"frac","status":"needsAction","due":"2026-05-01T00:00:00.5Z"},
          {"id":"d1","title":"done","status":"completed","updated":"2026-01-09T01:02:03Z"},
          {"id":"stale","title":"stale","status":"needsAction","scheduled_time":[{"current":false,"start":"2026-04-01T00:00:00Z"}]}
        ]}]}"#;
        let mut s = mem_store(TZ).await;
        s.import_google(json).await.unwrap();
        let ix = s.index();
        let g = |i: &str| ix.task(tid(i)).unwrap();
        // last current entry wins, sub-second kept as instant (truncated to seconds)
        assert_eq!(
            g("e").when,
            Some(When::At(
                Utc.with_ymd_and_hms(2026, 4, 2, 10, 0, 0).unwrap()
            ))
        );
        // fractional zero is all-day; nonzero fraction is timed
        assert!(matches!(g("c").when, Some(When::AllDay(_))));
        assert!(matches!(g("b").when, Some(When::AllDay(_))));
        assert!(matches!(g("f").when, Some(When::At(_))));
        assert_eq!(g("stale").when, None);
        assert_eq!(
            g("d1").completed_at,
            Some(Utc.with_ymd_and_hms(2026, 1, 9, 1, 2, 3).unwrap())
        );
        // order: e (Apr), c/b (May 1 all-day, by title: b then c), f (May 1 timed, after midnight), then undated by title
        let mut ids = ["e", "c", "b", "f", "u", "d1", "stale"];
        ids.sort_by_key(|i| g(i).order.clone().unwrap());
        assert_eq!(ids, ["e", "b", "c", "f", "d1", "stale", "u"]);
    }

    /// Aggregate-only check against a private Takeout file:
    /// `PRIO_REAL_TAKEOUT=<path> cargo test -p prio-core --release real_takeout -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn real_takeout_aggregates() {
        let Ok(path) = std::env::var("PRIO_REAL_TAKEOUT") else {
            eprintln!("PRIO_REAL_TAKEOUT not set; skipping");
            return;
        };
        let json = std::fs::read_to_string(path).unwrap();
        let mut s = mem_store(TZ).await;
        let t = std::time::Instant::now();
        let r = s.import_google(&json).await.unwrap();
        eprintln!("first import: {r:?} in {:?}", t.elapsed());
        let ix = s.index();
        let mut counts: Vec<usize> = views::lists(ix, crate::test_support::today())
            .iter()
            .map(|l| ix.tasks.values().filter(|t| t.list == l.key).count())
            .collect();
        counts.sort_unstable();
        eprintln!(
            "lists: {}, tasks per list (sorted): {counts:?}",
            counts.len()
        );
        let t = std::time::Instant::now();
        let r2 = s.import_google(&json).await.unwrap();
        eprintln!("second import: {r2:?} in {:?}", t.elapsed());
        assert_eq!(
            (r2.tasks_created, r2.tasks_updated, r2.lists_created),
            (0, 0, 0)
        );
    }
}
