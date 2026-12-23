//! Performance budget at 5,000 tasks (the real data is about 2,300).
//! Run: `cargo test --release -p velvet-core --test perf -- --ignored --nocapture`.
//! Timings are always printed; budgets are asserted only in release builds.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use chrono::{Duration, NaiveDate, TimeZone, Utc};
use std::time::{Duration as StdDuration, Instant};
use taskchampion::storage::AccessMode;
use taskchampion::{Operations, Replica, SqliteStorage, TaskData};
use uuid::Uuid;
use velvet_core::agenda::agenda;
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::order::key_between;
use velvet_core::record::{write_list_fields, write_task_fields};
use velvet_core::search::{SearchIn, SearchQuery, SearchStatus, search};
use velvet_core::store::Store;
use velvet_core::views::list_view;
use velvet_core::{
    Freq, ListKey, ListRecord, NewTask, RepeatEnd, RepeatRule, SortMode, TaskId, TaskRecord,
    TaskStatus, When,
};

const TZ: chrono_tz::Tz = chrono_tz::UTC;
const TASKS: usize = 5000;
const LISTS: usize = 8;

/// Small deterministic LCG (seeded), so the dataset is identical every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pct(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

async fn generate(dir: &std::path::Path) {
    let storage = SqliteStorage::new(dir, AccessMode::ReadWrite, true)
        .await
        .unwrap();
    let mut replica = Replica::new(storage);
    let mut rng = Rng(42);
    let mut ops = Operations::new();
    let mut names = Vec::new();
    for i in 0..LISTS {
        let rec = ListRecord {
            uuid: Uuid::from_u128(1000 + i as u128),
            name: format!("List {i}"),
            order: Some(format!("{}", (b'a' + i as u8) as char)),
            sort: SortMode::MyOrder,
            deleted: false,
        };
        let mut data = TaskData::create(rec.uuid, &mut ops);
        write_list_fields(&mut data, &rec, None, &mut ops);
        names.push(rec.name);
    }
    let mut last_order: Vec<Option<String>> = vec![None; LISTS];
    let base = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    // (parent id, list index, subtasks still to create)
    let mut pending_parent: Option<(TaskId, usize, u32)> = None;
    for n in 0..TASKS {
        let id = TaskId(Uuid::from_u128(1_000_000 + n as u128));
        let (list_idx, parent) = match &mut pending_parent {
            Some((p, l, left)) => {
                let r = (*l, Some(*p));
                *left -= 1;
                if *left == 0 {
                    pending_parent = None;
                }
                r
            }
            None => {
                // List 0 is the largest.
                let l = if rng.pct(40) {
                    0
                } else {
                    rng.below(LISTS as u64) as usize
                };
                if rng.pct(10) {
                    pending_parent = Some((id, l, 1 + rng.below(3) as u32));
                }
                (l, None)
            }
        };
        let order = key_between(last_order[list_idx].as_deref(), None);
        last_order[list_idx] = Some(order.clone());
        let completed = rng.pct(30);
        let when = if rng.pct(30) {
            let d = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()
                + Duration::days(rng.below(400) as i64);
            Some(if rng.pct(50) {
                When::AllDay(d)
            } else {
                When::At(Utc.from_utc_datetime(&d.and_hms_opt(rng.below(24) as u32, 0, 0).unwrap()))
            })
        } else {
            None
        };
        let repeat = (when.is_some() && parent.is_none() && rng.pct(20)).then(|| RepeatRule {
            freq: Freq::Weekly,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEnd::Never,
        });
        let at = base + Duration::minutes(n as i64);
        let rec = TaskRecord {
            id,
            title: format!("Task number {n} with a reasonably long title"),
            details: if rng.pct(30) {
                "Some details\nover two lines".into()
            } else {
                String::new()
            },
            list: ListKey::Named(names[list_idx].clone()),
            parent,
            order: Some(order),
            when,
            // Every tenth task but repeats (whose deadline would move them), so
            // the agenda has deadline rows; no rng draw, so the rest of the
            // data is unchanged.
            deadline: (repeat.is_none() && n % 10 == 7).then(|| {
                NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + Duration::days((n * 37 % 400) as i64)
            }),
            starred_at: rng.pct(20).then_some(at),
            status: if completed {
                TaskStatus::Completed
            } else {
                TaskStatus::Open
            },
            iter: repeat.as_ref().map(|r| r.to_iter(TZ)),
            iter_type: repeat.as_ref().map(|_| "fixed+".to_string()),
            repeat,
            iter_count: 1,
            wait: None,
            entry: Some(at),
            completed_at: completed.then_some(at),
            completed_with: None,
            series_end: None,
            google_id: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        let mut data = TaskData::create(id.0, &mut ops);
        write_task_fields(&mut data, &rec, None, TZ, &mut ops);
        if n % 500 == 499 {
            replica
                .commit_operations(std::mem::take(&mut ops))
                .await
                .unwrap();
        }
    }
    replica.commit_operations(ops).await.unwrap();
}

/// The generator's distribution is part of what the budgets mean: if it
/// drifts (say the repeat share falls from 5% to 4.3%), the numbers are not
/// comparable any more, so check it. Shares are in percent of all tasks.
fn assert_distribution(index: &velvet_core::index::Index) {
    let total = index.tasks.len() as f64;
    let share = |f: &dyn Fn(&TaskRecord) -> bool| {
        index.tasks.values().filter(|t| f(t)).count() as f64 * 100.0 / total
    };
    let completed = share(&|t| t.status == TaskStatus::Completed);
    let dated = share(&|t| t.when.is_some());
    let starred = share(&|t| t.starred_at.is_some());
    let repeating = share(&|t| t.repeat.is_some());
    let subtasks = share(&|t| t.parent.is_some());
    let in_list0 = share(&|t| t.list == ListKey::Named("List 0".into()));
    let deadlines = share(&|t| t.deadline.is_some());
    println!(
        "distribution: completed {completed:.1}%, dated {dated:.1}%, starred {starred:.1}%,          repeating {repeating:.1}%, subtasks {subtasks:.1}%, list 0 {in_list0:.1}%, deadline {deadlines:.1}%"
    );
    let near = |what: &str, got: f64, want: f64, tol: f64| {
        assert!(
            (got - want).abs() <= tol,
            "{what} share is {got:.1}%, expected about {want}% (+/- {tol})"
        );
    };
    near("completed", completed, 30.0, 2.5);
    near("dated", dated, 30.0, 2.5);
    near("starred", starred, 20.0, 2.5);
    near("repeating", repeating, 5.0, 0.5);
    near("deadline", deadlines, 9.5, 0.5);
    near("list 0", in_list0, 40.0 + 60.0 / LISTS as f64, 4.0);
    assert!(subtasks > 10.0, "subtasks share is {subtasks:.1}%");
    // Repeating tasks are always dated top-level tasks.
    assert!(
        index
            .tasks
            .values()
            .filter(|t| t.repeat.is_some())
            .all(|t| t.when.is_some() && t.parent.is_none())
    );
}

fn median(mut v: Vec<StdDuration>) -> StdDuration {
    v.sort();
    v[v.len() / 2]
}

fn ms(d: StdDuration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[tokio::test]
#[ignore = "performance budget; run with --release -- --ignored"]
async fn perf_5000_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let t = Instant::now();
    generate(dir.path()).await;
    println!("generated {TASKS} tasks in {:.0} ms", ms(t.elapsed()));

    // Reopen: open plus full index build.
    let mut reopen = Vec::new();
    for _ in 0..5 {
        let storage = SqliteStorage::new(dir.path(), AccessMode::ReadWrite, true)
            .await
            .unwrap();
        let t = Instant::now();
        let store = Store::open(storage, TZ).await.unwrap();
        reopen.push(t.elapsed());
        assert_eq!(store.index().tasks.len(), TASKS);
        if reopen.len() == 1 {
            assert_distribution(store.index());
        }
    }
    let reopen = median(reopen);

    // List view for the largest list.
    let storage = SqliteStorage::new(dir.path(), AccessMode::ReadWrite, true)
        .await
        .unwrap();
    let store = Store::open(storage, TZ).await.unwrap();
    let index = store.index();
    let largest = (0..LISTS)
        .map(|i| ListKey::Named(format!("List {i}")))
        .max_by_key(|k| index.tasks.values().filter(|t| &t.list == k).count())
        .unwrap();
    let size = index.tasks.values().filter(|t| t.list == largest).count();
    // After every date in the data, so all repeats are missed, some by a year.
    let now = Utc.with_ymd_and_hms(2027, 2, 6, 12, 0, 0).unwrap();
    let time_view = |now: chrono::DateTime<Utc>| {
        let mut view = Vec::new();
        for _ in 0..6 {
            let t = Instant::now();
            let v = list_view(index, &largest, now.date_naive(), now).unwrap();
            view.push(t.elapsed());
            assert!(!v.open.is_empty());
        }
        median(view.split_off(1)) // the first one warms up
    };
    let view = time_view(now);
    // Not a budget: how the cost grows for repeats nobody has touched for long.
    let view_2100 = time_view(velvet_core::test_support::now());
    // Search over every list: a two-word query with the default filters, the
    // same over completed tasks and details too, and one that matches every task.
    let time_search = |text: &str, status, fields| {
        let query = SearchQuery {
            text: text.into(),
            status,
            fields,
            lists: None,
            ..SearchQuery::default()
        };
        let mut took = Vec::new();
        let mut found = 0;
        for _ in 0..6 {
            let t = Instant::now();
            let r = search(index, &query, now.date_naive(), now);
            took.push(t.elapsed());
            found = r.groups.iter().map(|g| g.count).sum();
        }
        (median(took.split_off(1)), found)
    };
    let (search_open, found_open) = time_search("number 12", SearchStatus::Open, SearchIn::Title);
    let (search_both, found_both) =
        time_search("number 12", SearchStatus::Both, SearchIn::TitleAndDetails);
    let (search_all, found_all) =
        time_search("task title", SearchStatus::Both, SearchIn::TitleAndDetails);
    assert!(found_open > 0 && found_both > found_open);
    assert_eq!(found_all, TASKS);
    // The agenda reads every list: after all the data (everything is Past and
    // every repeat is missed), and mid-way (rows on many later days).
    let time_agenda = |now: chrono::DateTime<Utc>| {
        let mut took = Vec::new();
        let mut rows = 0;
        for _ in 0..6 {
            let t = Instant::now();
            let v = agenda(index, now.date_naive(), now);
            took.push(t.elapsed());
            rows = v.days.iter().map(|d| d.rows.len()).sum::<usize>();
            assert!(rows > 0);
        }
        (median(took.split_off(1)), rows)
    };
    let (agenda_after, rows_after) = time_agenda(now);
    let (agenda_mid, rows_mid) = time_agenda(Utc.with_ymd_and_hms(2026, 7, 1, 12, 0, 0).unwrap());
    drop(store);

    // Edit: one AddTask round-trip through the engine.
    let engine = Engine::open_sqlite(dir.path().to_path_buf(), EngineConfig { tz: TZ })
        .await
        .unwrap();
    let add = |n: usize| {
        Command::AddTask(NewTask {
            list: largest.clone(),
            parent: None,
            title: format!("Perf task {n}"),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
            nag: None,
            priority: None,
            tags: vec![],
        })
    };
    engine.exec(add(0)).await.unwrap(); // warm-up
    let mut edit = Vec::new();
    for n in 1..=5 {
        let t = Instant::now();
        engine.exec(add(n)).await.unwrap();
        edit.push(t.elapsed());
    }
    let edit = median(edit);

    println!(
        "reopen (open + index build): {:.1} ms (budget 1500)",
        ms(reopen)
    );
    println!(
        "list_view, largest list ({size} tasks): {:.2} ms (budget 20)",
        ms(view)
    );
    println!("the same in the year 2100: {:.2} ms", ms(view_2100));
    println!(
        "search, open titles ({found_open} found): {:.2} ms (budget 20)",
        ms(search_open)
    );
    println!(
        "search, all titles and details ({found_both} found): {:.2} ms (budget 20)",
        ms(search_both)
    );
    println!(
        "search matching every task ({found_all} found): {:.2} ms (budget 20)",
        ms(search_all)
    );
    println!(
        "agenda, after all dates ({rows_after} rows): {:.2} ms (budget 20)",
        ms(agenda_after)
    );
    println!(
        "agenda, mid-year ({rows_mid} rows): {:.2} ms (budget 20)",
        ms(agenda_mid)
    );
    println!("exec(AddTask) round-trip: {:.1} ms (budget 150)", ms(edit));

    #[cfg(debug_assertions)]
    println!("note: debug build, so the budgets are not asserted (use --release)");
    #[cfg(not(debug_assertions))]
    {
        assert!(ms(reopen) < 1500.0, "reopen over budget");
        assert!(ms(view) < 20.0, "list view over budget");
        assert!(ms(search_open) < 20.0, "search over budget");
        assert!(ms(search_both) < 20.0, "search over budget");
        assert!(ms(search_all) < 20.0, "search over budget");
        assert!(ms(agenda_after) < 20.0, "agenda over budget");
        assert!(ms(agenda_mid) < 20.0, "agenda over budget");
        assert!(ms(edit) < 150.0, "edit over budget");
    }
}
