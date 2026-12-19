//! One repeating task changed on several devices at once, on the session route
//! of a real velvet-server. Skipped locally when the binary is missing
//! (`cargo build -p velvet-server`).
//!
//! `REPEAT_RUNS` sets how many random runs `random_edits_on_three_devices`
//! does (default 12), from seed `REPEAT_FIRST` on (default 1); `REPEAT_SEED`
//! runs one seed and prints its steps.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use chrono::{Duration, NaiveDate, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};
use taskchampion::SqliteStorage;
use taskchampion::storage::AccessMode;
use tempfile::TempDir;
use velvet_core::keys::MODIFIED;
use velvet_core::store::Store;
use velvet_core::successor::successor_id;
use velvet_core::sync::SyncConfig;
use velvet_core::test_support::{Account, VelvetServer, now, spawn_velvet_server, today};
use velvet_core::views::{list_view, lists, reminders, starred_view};
use velvet_core::{
    Freq, ListKey, NewTask, RepeatEnd, RepeatRule, TaskId, TaskPatch, TaskStatus, When,
};

const TZ: chrono_tz::Tz = chrono_tz::UTC;

struct Device {
    store: Store<SqliteStorage>,
    cfg: SyncConfig,
    _dir: TempDir,
}

impl Device {
    async fn new(account: &Account) -> Device {
        let dir = TempDir::new().unwrap();
        let storage = SqliteStorage::new(dir.path(), AccessMode::ReadWrite, true)
            .await
            .unwrap();
        Device {
            store: Store::open(storage, TZ).await.unwrap(),
            cfg: account.config(false),
            _dir: dir,
        }
    }

    async fn sync(&mut self) {
        self.store.sync(&self.cfg).await.unwrap();
    }

    /// Every stored record without `modified`, deleted ones included.
    async fn records(&mut self) -> BTreeMap<String, BTreeMap<String, String>> {
        let json = self.store.export_json().await.unwrap();
        let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
        doc["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let mut data: BTreeMap<String, String> =
                    serde_json::from_value(r["data"].clone()).unwrap();
                data.remove(MODIFIED);
                (r["uuid"].as_str().unwrap().to_string(), data)
            })
            .collect()
    }

    /// The open tasks the list shows, on a day far enough ahead that nothing
    /// is hidden for being in the future.
    fn shown(&self) -> Vec<TaskId> {
        let view = list_view(self.store.index(), &ListKey::MyTasks, today(), now()).unwrap();
        view.open.into_iter().map(|n| n.task.id).collect()
    }

    fn status(&self, id: TaskId) -> Option<TaskStatus> {
        self.store.index().task(id).map(|t| t.status)
    }

    fn when(&self, id: TaskId) -> Option<When> {
        self.store.index().task(id).unwrap().when.clone()
    }

    async fn reschedule(&mut self, id: TaskId, when: When) {
        let patch = TaskPatch {
            when: Some(Some(when)),
            ..Default::default()
        };
        self.store.update_task(id, patch).await.unwrap();
    }

    async fn complete(&mut self, id: TaskId) -> TaskId {
        self.store.complete(id).await.unwrap().expect("a successor")
    }
}

fn day(n: i64) -> NaiveDate {
    Utc::now().date_naive() + Duration::days(n)
}

fn all_day(n: i64) -> When {
    When::AllDay(day(n))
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

async fn seed(d: &mut Device, when: When) -> TaskId {
    let task = NewTask {
        list: ListKey::MyTasks,
        parent: None,
        title: "r".into(),
        details: String::new(),
        when: Some(when),
        deadline: None,
        starred: true,
        repeat: Some(daily()),
    };
    d.store.add_task(task).await.unwrap()
}

/// Two synced devices with one daily task, last due three days ago.
async fn pair(srv: &VelvetServer) -> (Device, Device, TaskId) {
    let account = Account::new(srv).await;
    let (mut a, mut b) = (Device::new(&account).await, Device::new(&account).await);
    let id = seed(&mut a, all_day(-3)).await;
    a.sync().await;
    b.sync().await;
    (a, b, id)
}

/// Syncs both devices, `b` first or not, until each has what the other sent,
/// and checks that they hold the same records and show at most one open task.
async fn settle(a: &mut Device, b: &mut Device, b_first: bool) -> Vec<TaskId> {
    for _ in 0..2 {
        if b_first {
            b.sync().await;
            a.sync().await;
        } else {
            a.sync().await;
            b.sync().await;
        }
    }
    assert_eq!(a.records().await, b.records().await, "the devices disagree");
    assert_eq!(a.shown(), b.shown());
    let shown = a.shown();
    assert!(shown.len() <= 1, "more than one open task: {shown:?}");
    shown
}

/// Every row of the design's two-device table that saves no moved dates.
#[tokio::test]
async fn two_devices_change_one_repeat() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        // Both complete the same occurrence.
        let (mut a, mut b, id) = pair(&srv).await;
        let next = a.complete(id).await;
        assert_eq!(b.complete(id).await, next);
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);

        // One completes twice, the other once.
        let (mut a, mut b, id) = pair(&srv).await;
        let second = a.complete(id).await;
        let third = a.complete(second).await;
        b.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [third]);

        // One completes and deletes the series, the other completes.
        let (mut a, mut b, id) = pair(&srv).await;
        let next = a.complete(id).await;
        a.store.delete_task(next).await.unwrap();
        b.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, []);

        // One reschedules, the other then completes.
        let (mut a, mut b, id) = pair(&srv).await;
        a.reschedule(id, all_day(5)).await;
        let next = b.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);

        // One completes, the other reschedules the next occurrence later on.
        let (mut a, mut b, id) = pair(&srv).await;
        let next = a.complete(id).await;
        settle(&mut a, &mut b, b_first).await;
        b.reschedule(next, all_day(5)).await;
        a.store
            .update_task(
                next,
                TaskPatch {
                    title: Some("renamed".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        assert_eq!(a.when(next), Some(all_day(5)));
    }
}

/// One device un-completes an occurrence after another completed later ones.
/// Both open tasks are stored; only the later one counts.
#[tokio::test]
async fn uncompleting_behind_another_device_shows_one_task() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, first) = pair(&srv).await;
        let second = a.complete(first).await;
        settle(&mut a, &mut b, b_first).await;

        b.store.uncomplete(first).await.unwrap();
        let third = a.complete(second).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [third]);

        // Nor is the earlier one counted, starred or reminded.
        for d in [&a, &b] {
            assert_eq!(d.status(first), Some(TaskStatus::Open), "still stored");
            let index = d.store.index();
            assert_eq!(lists(index, today(), now())[0].open_count, 1);
            let starred = starred_view(index, today(), now());
            assert_eq!(starred.iter().map(|t| t.id).collect::<Vec<_>>(), [third]);
            let nine = chrono::NaiveTime::from_hms_opt(9, 0, 0);
            let (from, to) = (Utc::now() - Duration::days(30), now());
            let reminded = reminders(index, from, to, nine);
            assert!(reminded.iter().all(|r| r.task != first), "{reminded:?}");
        }

        // Going on with the series doesn't bring the earlier one back, and
        // neither does deleting it.
        let fourth = b.complete(third).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [fourth]);
        a.store.delete_task(fourth).await.unwrap();
        assert_eq!(settle(&mut a, &mut b, b_first).await, []);
    }
}

/// A small seeded generator, so that a failing run can be repeated.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// Every task of the series that starts at `root`, oldest first.
fn series(d: &Device, root: TaskId) -> Vec<TaskId> {
    let next = |id: &TaskId| Some(TaskId(successor_id(id.0)));
    std::iter::successors(Some(root), next)
        .take_while(|id| d.store.index().task(*id).is_some())
        .collect()
}

/// One run; returns what went wrong, if anything, and its steps.
async fn random_run(srv: &VelvetServer, seed_n: u64) -> (Vec<String>, Vec<String>) {
    let mut rng = Rng(seed_n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let account = Account::new(srv).await;
    let mut devices = Vec::new();
    for _ in 0..3 {
        devices.push(Device::new(&account).await);
    }
    let root = seed(&mut devices[0], all_day(-3)).await;
    for d in devices.iter_mut() {
        d.sync().await;
    }
    let mut log = Vec::new();
    // The dates people set, while nothing they did later replaced them.
    let mut set: HashMap<TaskId, When> = HashMap::new();
    // The steps that complete or reopen, and which of them each device (and the
    // server, last) has seen: a delete only ends what its device knew about.
    let mut moves: HashSet<usize> = HashSet::new();
    let mut seen: Vec<HashSet<usize>> = vec![HashSet::new(); 4];
    let mut seen_by_delete = None;
    for step in 0..16 {
        let i = rng.below(3) as usize;
        let d = &mut devices[i];
        let open = d.shown().last().copied();
        match (rng.below(16), open) {
            (0..=4, Some(id)) => {
                let next = d.store.complete(id).await.unwrap();
                set.remove(&id);
                moves.insert(step);
                seen[i].insert(step);
                if let Some(next) = next {
                    set.remove(&next);
                }
                log.push(format!("{i} complete"));
            }
            (5 | 6, _) => {
                let last = series(d, root)
                    .into_iter()
                    .rfind(|id| d.status(*id) == Some(TaskStatus::Completed));
                if let Some(id) = last {
                    d.store.uncomplete(id).await.unwrap();
                    set.remove(&id);
                    set.remove(&TaskId(successor_id(id.0)));
                    moves.insert(step);
                    seen[i].insert(step);
                    log.push(format!("{i} uncomplete"));
                }
            }
            (7, _) => {
                if d.store.undo().await.unwrap() {
                    set.clear();
                    moves.insert(step);
                    seen[i].insert(step);
                    log.push(format!("{i} undo"));
                }
            }
            (8 | 9, Some(id)) => {
                let n = rng.below(6) as i64;
                // The date it already has is no edit: nothing is written.
                if d.when(id) != Some(all_day(n)) {
                    d.reschedule(id, all_day(n)).await;
                    set.insert(id, all_day(n));
                }
                log.push(format!("{i} reschedule +{n}"));
            }
            (10, Some(id)) => {
                let interval = 1 + rng.below(3) as u32;
                let rule = RepeatRule {
                    interval,
                    ..daily()
                };
                let patch = TaskPatch {
                    repeat: Some(Some(rule)),
                    ..Default::default()
                };
                d.store.update_task(id, patch).await.unwrap();
                log.push(format!("{i} every {interval} days"));
            }
            (11, Some(id)) if rng.below(4) == 0 => {
                d.store.delete_task(id).await.unwrap();
                set.remove(&id);
                seen_by_delete = Some(seen[i].clone());
                log.push(format!("{i} delete"));
            }
            (12.., _) => {
                d.sync().await;
                let both = &seen[i] | &seen[3];
                (seen[i], seen[3]) = (both.clone(), both);
                log.push(format!("{i} sync"));
            }
            _ => {}
        }
    }
    for _ in 0..2 {
        for d in devices.iter_mut() {
            d.sync().await;
        }
    }

    let mut wrong = Vec::new();
    let records = devices[0].records().await;
    for d in &mut devices[1..] {
        if d.records().await != records {
            wrong.push("the devices disagree".to_string());
        }
    }
    let d = &devices[0];
    // A one-off (an instance reopened once its series was gone) isn't part of it.
    let mut shown = d.shown();
    shown.retain(|id| d.store.index().task(*id).unwrap().iter.is_some());
    if shown.len() > 1 {
        wrong.push(format!("{} open tasks", shown.len()));
    }
    // See `deleting_and_completing_one_occurrence` for the exception.
    if seen_by_delete.is_some_and(|seen| moves.is_subset(&seen)) && !shown.is_empty() {
        wrong.push("a deleted series is back".to_string());
    }
    for (id, when) in &set {
        if d.status(*id) == Some(TaskStatus::Open) && d.when(*id).as_ref() != Some(when) {
            wrong.push(format!("lost the date {when:?}, got {:?}", d.when(*id)));
        }
    }
    for id in series(d, root) {
        let t = d.store.index().task(id).unwrap();
        log.push(format!(
            "  #{} {:?} {:?} repeats={}",
            t.iter_count,
            t.status,
            t.when,
            t.iter.is_some()
        ));
    }
    (wrong, log)
}

#[tokio::test]
async fn random_edits_on_three_devices() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let env = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let seeds = match env("REPEAT_SEED") {
        Some(n) => n..=n,
        None => {
            let first = env("REPEAT_FIRST").unwrap_or(1);
            first..=first + env("REPEAT_RUNS").unwrap_or(12) - 1
        }
    };
    let mut failed = Vec::new();
    for n in seeds.clone() {
        let (wrong, log) = random_run(&srv, n).await;
        if !wrong.is_empty() || env("REPEAT_SEED").is_some() {
            println!("seed {n}: {}\n  {}", wrong.join("; "), log.join("\n  "));
        }
        if !wrong.is_empty() {
            failed.push(n);
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} runs failed: seeds {failed:?}",
        failed.len(),
        seeds.count()
    );
}

/// One device deletes the task, another completes it before they sync: the
/// series goes on with the next occurrence, whichever came first.
#[tokio::test]
async fn deleting_and_completing_one_occurrence() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        for delete_first in [false, true] {
            let (mut a, mut b, id) = pair(&srv).await;
            if delete_first {
                a.store.delete_task(id).await.unwrap();
            }
            let next = b.complete(id).await;
            if !delete_first {
                a.store.delete_task(id).await.unwrap();
            }
            assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        }
    }
}
