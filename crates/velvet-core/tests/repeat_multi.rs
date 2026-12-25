//! One repeating task changed on several devices at once, on the session route
//! of a real velvet-server. Skipped locally when the binary is missing
//! (`cargo build -p velvet-server`).
//!
//! `REPEAT_RUNS` sets how many random runs `random_edits_on_three_devices`
//! does (default 12), from seed `REPEAT_FIRST` on (default 1); `REPEAT_SEED`
//! runs one seed and prints its steps.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;
use taskchampion::SqliteStorage;
use taskchampion::storage::AccessMode;
use tempfile::TempDir;
use velvet_core::keys::MODIFIED;
use velvet_core::store::Store;
use velvet_core::successor::successor_id;
use velvet_core::sync::SyncConfig;
use velvet_core::test_support::{Account, VelvetServer, spawn_velvet_server};
use velvet_core::views::{list_view, lists, reminders, starred_view, task};
use velvet_core::{
    Freq, ListKey, MoveTo, NewTask, RepeatEnd, RepeatRule, TaskId, TaskItem, TaskPatch, TaskStatus,
    When,
};

const TZ: chrono_tz::Tz = chrono_tz::UTC;

/// When the tests started. Every device's clock starts at noon (UTC) of that
/// day, so that no test sees a midnight it didn't ask for.
fn start() -> DateTime<Utc> {
    static START: OnceLock<DateTime<Utc>> = OnceLock::new();
    *START.get_or_init(Utc::now)
}

fn clock(ahead: Duration) -> Duration {
    let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();
    start().date_naive().and_time(noon).and_utc() - start() + ahead
}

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
        let mut store = Store::open(storage, TZ).await.unwrap();
        store.set_clock_offset(clock(Duration::zero()));
        Device {
            store,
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

    /// Moves this device's clock to noon, `days` after the start.
    fn on_day(&mut self, days: i64) {
        self.store.set_clock_offset(clock(Duration::days(days)));
    }

    /// Today, where this device is.
    fn today(&self) -> NaiveDate {
        let tz = &self.store.index().tz;
        self.store.now().with_timezone(tz).date_naive()
    }

    /// The open tasks the list shows.
    fn shown(&self) -> Vec<TaskId> {
        let (today, now) = (self.today(), self.store.now());
        let view = list_view(self.store.index(), &ListKey::MyTasks, today, now).unwrap();
        view.open.into_iter().map(|n| n.task.id).collect()
    }

    /// A task as the apps show it.
    fn item(&self, id: TaskId) -> TaskItem {
        task(self.store.index(), id, self.today(), self.store.now()).unwrap()
    }

    fn status(&self, id: TaskId) -> Option<TaskStatus> {
        self.store.index().task(id).map(|t| t.status)
    }

    /// The stored date.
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
    start().date_naive() + Duration::days(n)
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
    seed_rule(d, when, daily()).await
}

async fn seed_rule(d: &mut Device, when: When, rule: RepeatRule) -> TaskId {
    let task = NewTask {
        list: ListKey::MyTasks,
        parent: None,
        title: "r".into(),
        details: String::new(),
        when: Some(when),
        deadline: None,
        starred: true,
        repeat: Some(rule),
        nag: None,
        priority: None,
        tags: vec![],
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
            let (today, now) = (d.today(), d.store.now());
            assert_eq!(lists(index, today, now)[0].open_count, 1);
            let starred = starred_view(index, today, now);
            assert_eq!(starred.iter().map(|t| t.id).collect::<Vec<_>>(), [third]);
            let nine = NaiveTime::from_hms_opt(9, 0, 0);
            let (from, to) = (now - Duration::days(30), now + Duration::days(30));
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

/// A missed repeat shows its current occurrence on every device, and nothing
/// is stored for it: not by showing it, by a new day or by syncing.
#[tokio::test]
async fn a_missed_repeat_moves_without_a_write() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (mut a, mut b, id) = pair(&srv).await;
    let stored = a.records().await;
    for today in 0..4 {
        a.on_day(today);
        // The other one is offline, and some days behind.
        b.on_day(today / 2);
        assert_eq!(a.item(id).when, Some(all_day(today)));
        assert!(!a.item(id).overdue);
        assert_eq!(b.item(id).when, Some(all_day(today / 2)));
        assert_eq!(settle(&mut a, &mut b, today % 2 == 0).await, [id]);
        assert_eq!(a.records().await, stored);
        assert_eq!(b.records().await, stored);
    }
}

/// Two devices complete the same missed occurrence, on the same day or not.
#[tokio::test]
async fn completing_a_missed_repeat_on_two_devices() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        for (a_day, b_day) in [(0, 0), (0, 1), (1, 0), (0, 7)] {
            let (mut a, mut b, id) = pair(&srv).await;
            a.on_day(a_day);
            b.on_day(b_day);
            let next = a.complete(id).await;
            assert_eq!(a.when(next), Some(all_day(a_day + 1)));
            assert_eq!(b.complete(id).await, next);
            assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
            // The next date comes from the device that completed it last.
            assert_eq!(a.when(next), Some(all_day(a_day.max(b_day) + 1)));
            assert_eq!(a.when(id), Some(all_day(-3)), "no date was written");
        }

        // One goes on for a week while the other, offline, completes the
        // first one at the end of it.
        let (mut a, mut b, id) = pair(&srv).await;
        let mut open = id;
        for today in 0..7 {
            a.on_day(today);
            open = a.complete(open).await;
        }
        b.on_day(7);
        b.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [open]);
        assert_eq!(a.when(open), Some(all_day(7)));
    }
}

/// A date someone picks is kept, also when it is missed on the other device.
#[tokio::test]
async fn a_picked_date_outlives_a_missed_one() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, id) = pair(&srv).await;
        a.reschedule(id, all_day(5)).await;
        b.on_day(1);
        assert_eq!(b.item(id).when, Some(all_day(1)));
        // An edit that has nothing to do with the date.
        let patch = TaskPatch {
            title: Some("renamed".into()),
            ..Default::default()
        };
        b.store.update_task(id, patch).await.unwrap();
        assert_eq!(settle(&mut a, &mut b, b_first).await, [id]);
        for d in [&a, &b] {
            assert_eq!(d.item(id).when, Some(all_day(5)));
            assert_eq!(d.item(id).title, "renamed");
        }
    }
}

/// Two time zones where the day differs, and clocks that are a day wrong.
#[tokio::test]
async fn time_zones_and_wrong_clocks() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        // Noon in UTC is the next day already on Kiritimati (UTC+14).
        let (mut a, mut b, id) = pair(&srv).await;
        a.store
            .set_tz(chrono_tz::America::Los_Angeles)
            .await
            .unwrap();
        b.store
            .set_tz(chrono_tz::Pacific::Kiritimati)
            .await
            .unwrap();
        assert_eq!(a.item(id).when, Some(all_day(0)));
        assert_eq!(b.item(id).when, Some(all_day(1)));
        let next = a.complete(id).await;
        assert_eq!(b.complete(id).await, next);
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        assert_eq!(a.item(next).when, b.item(next).when);
        assert_eq!(a.item(next).when, Some(all_day(2)));

        // One clock a day ahead, then a day behind.
        for wrong in [1, -1] {
            let (mut a, mut b, id) = pair(&srv).await;
            b.on_day(wrong);
            let next = a.complete(id).await;
            b.complete(id).await;
            assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
            // Set right again, both show the same.
            b.on_day(0);
            assert_eq!(a.item(next).when, b.item(next).when);
        }
    }
}

/// An all-day repeat keeps its weekday, whichever zone completes it.
#[tokio::test]
async fn a_weekday_stays_the_same_in_another_zone() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let zones = [
        chrono_tz::America::Los_Angeles,
        chrono_tz::Asia::Tokyo,
        chrono_tz::Pacific::Kiritimati,
    ];
    for made_in in zones {
        for done_in in zones {
            let account = Account::new(&srv).await;
            let (mut a, mut b) = (Device::new(&account).await, Device::new(&account).await);
            a.store.set_tz(made_in).await.unwrap();
            b.store.set_tz(done_in).await.unwrap();
            let monday = (1..8)
                .map(day)
                .find(|d| d.weekday() == chrono::Weekday::Mon);
            let monday = monday.unwrap() - Duration::days(21);
            let rule = RepeatRule {
                freq: Freq::Weekly,
                weekdays: vec![chrono::Weekday::Mon],
                ..daily()
            };
            let id = seed_rule(&mut a, When::AllDay(monday), rule).await;
            a.sync().await;
            b.sync().await;
            let last_monday = (0..7).map(|n| b.today() - Duration::days(n));
            let last_monday = last_monday
                .into_iter()
                .find(|d| d.weekday() == chrono::Weekday::Mon)
                .unwrap();
            let case = format!("made in {made_in}, done in {done_in}");
            assert_eq!(b.item(id).when, Some(When::AllDay(last_monday)), "{case}");
            let next = b.complete(id).await;
            let want = When::AllDay(last_monday + Duration::days(7));
            assert_eq!(b.item(next).when, Some(want.clone()), "{case}");
            b.sync().await;
            a.sync().await;
            assert_eq!(a.item(next).when, Some(want), "{case}");
        }
    }
}

/// "Mark completed" on a notification is for the day it was shown for.
#[tokio::test]
async fn completing_from_an_old_notification() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, id) = pair(&srv).await;
        let nine = |n| Utc.from_utc_datetime(&day(n).and_hms_opt(9, 0, 0).unwrap());

        // Yesterday's, on the day after: nothing happens.
        a.on_day(1);
        assert_eq!(a.store.complete_reminded(id, nine(0)).await.unwrap(), None);
        assert_eq!(a.item(id).when, Some(all_day(1)));

        // The other device did today's already.
        b.on_day(1);
        let next = b.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        assert_eq!(a.store.complete_reminded(id, nine(1)).await.unwrap(), None);
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);

        // Both do today's, not knowing of each other.
        a.on_day(2);
        b.on_day(2);
        let third = a.store.complete_reminded(next, nine(2)).await.unwrap();
        assert_eq!(b.complete(next).await, third.unwrap());
        assert_eq!(settle(&mut a, &mut b, b_first).await, [third.unwrap()]);
        assert_eq!(a.when(third.unwrap()), Some(all_day(3)));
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
    // In some runs one clock is a day wrong, or the devices are in other zones.
    let wrong_clock = match rng.below(6) {
        0 => 1,
        1 => -1,
        _ => 0,
    };
    let mut day_now = 0;
    devices[2].on_day(wrong_clock);
    if rng.below(3) == 0 {
        let store = &mut devices[1].store;
        store.set_tz(chrono_tz::America::Los_Angeles).await.unwrap();
        let store = &mut devices[2].store;
        store.set_tz(chrono_tz::Pacific::Kiritimati).await.unwrap();
    }
    let root = seed(&mut devices[0], all_day(-3)).await;
    for d in devices.iter_mut() {
        d.sync().await;
    }
    let mut log = vec![format!("device 2 is {wrong_clock} days off")];
    // The dates people set, while nothing they did later replaced them.
    let mut set: HashMap<TaskId, When> = HashMap::new();
    // Every date picked so far. TaskChampion drops the later of two equal
    // edits, so a third device's edit in between can win over a date picked twice.
    let mut picked: HashSet<(TaskId, i64)> = HashSet::new();
    // The steps that complete or reopen, and which of them each device (and the
    // server, last) has seen: a delete doesn't end what was reopened unseen.
    let mut moves: HashSet<usize> = HashSet::new();
    let mut completes: HashSet<usize> = HashSet::new();
    let mut seen: Vec<HashSet<usize>> = vec![HashSet::new(); 4];
    let mut seen_by_delete = None;
    for step in 0..20 {
        if rng.below(4) == 0 {
            day_now += 1 + rng.below(3) as i64;
            for (n, d) in devices.iter_mut().enumerate() {
                d.on_day(day_now + if n == 2 { wrong_clock } else { 0 });
            }
            log.push(format!("day {day_now}"));
        }
        let i = rng.below(3) as usize;
        let d = &mut devices[i];
        let open = d.shown().last().copied();
        match (rng.below(16), open) {
            (0..=4, Some(id)) => {
                let next = d.store.complete(id).await.unwrap();
                set.remove(&id);
                completes.insert(step);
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
                let n = day_now + rng.below(6) as i64 - 1;
                // The date it already has is no edit: nothing is written.
                if d.when(id) != Some(all_day(n)) {
                    d.reschedule(id, all_day(n)).await;
                    if picked.insert((id, n)) {
                        set.insert(id, all_day(n));
                    } else {
                        set.remove(&id);
                    }
                }
                log.push(format!("{i} reschedule to day {n}"));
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
                let before = d.when(id);
                match d.store.update_task(id, patch).await {
                    Ok(()) => log.push(format!("{i} every {interval} days")),
                    // A one-off that was reopened after its series went on.
                    Err(e) => assert_eq!(e.kind(), "invalid_input"),
                }
                // On a missed one this saves the date it shows.
                if d.when(id) != before {
                    set.remove(&id);
                }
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
    // The third round sends what the second made a device delete after its sync.
    for _ in 0..3 {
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
    if seen_by_delete.is_some_and(|seen| moves.is_subset(&(&seen | &completes)))
        && !shown.is_empty()
    {
        wrong.push("a deleted series is back".to_string());
    }
    // Missed or not, it is never a whole interval behind.
    for d in &devices {
        for id in d.shown() {
            let item = d.item(id);
            if let (Some(When::AllDay(on)), Some(rule)) = (item.when, item.repeat)
                && (d.today() - on).num_days() >= i64::from(rule.interval)
            {
                wrong.push(format!("shows {on} on {}", d.today()));
            }
        }
    }
    // "Later" means nothing when a clock is wrong.
    if wrong_clock != 0 {
        set.clear();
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
/// series ends, whichever came first.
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
            assert_eq!(settle(&mut a, &mut b, b_first).await, []);
            assert_eq!(a.status(next), Some(TaskStatus::Deleted));
        }
    }
}

/// The other device was further on: what it completed stays completed.
#[tokio::test]
async fn deleting_a_repeat_completed_twice_elsewhere() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, id) = pair(&srv).await;
        a.store.delete_task(id).await.unwrap();
        let second = b.complete(id).await;
        let third = b.complete(second).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, []);
        assert_eq!(a.status(second), Some(TaskStatus::Completed));
        assert_eq!(a.status(third), Some(TaskStatus::Deleted));
    }
}

/// Removing a completed occurrence doesn't end the series.
#[tokio::test]
async fn deleting_a_completed_occurrence() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, id) = pair(&srv).await;
        let next = b.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        a.store.delete_task(id).await.unwrap();
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        let third = b.complete(next).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [third]);
    }
}

/// An undone delete ends nothing, whether or not it was sent.
#[tokio::test]
async fn undoing_the_delete_of_a_repeat() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        for sent in [false, true] {
            let (mut a, mut b, id) = pair(&srv).await;
            a.store.delete_task(id).await.unwrap();
            if sent {
                a.sync().await;
            }
            assert!(a.store.undo().await.unwrap());
            if sent {
                a.sync().await;
            }
            let next = b.complete(id).await;
            assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        }
    }
}

/// Whoever reopens a task of a series that was deleted, and lets it repeat
/// again, keeps it.
#[tokio::test]
async fn a_deleted_repeat_brought_back_stays() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let repeats = || TaskPatch {
        repeat: Some(Some(daily())),
        ..Default::default()
    };
    for b_first in [false, true] {
        for reopen_second in [false, true] {
            let (mut a, mut b, id) = pair(&srv).await;
            a.store.delete_task(id).await.unwrap();
            let mut back = id;
            let second = b.complete(id).await;
            if reopen_second {
                b.complete(second).await;
                back = second;
            }
            assert_eq!(settle(&mut a, &mut b, b_first).await, []);

            b.store.uncomplete(back).await.unwrap();
            assert_eq!(settle(&mut a, &mut b, b_first).await, [back]);
            b.store.update_task(back, repeats()).await.unwrap();
            assert_eq!(settle(&mut a, &mut b, b_first).await, [back]);
            let next = b.complete(back).await;
            assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
        }
    }
}

/// The delete lost to a later reopening: the task is there, and goes on when
/// it is completed.
#[tokio::test]
async fn a_repeat_reopened_after_the_delete_goes_on() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, id) = pair(&srv).await;
        a.store.delete_task(id).await.unwrap();
        b.complete(id).await;
        b.store.uncomplete(id).await.unwrap();
        assert_eq!(settle(&mut a, &mut b, b_first).await, [id]);
        let next = a.complete(id).await;
        assert_eq!(settle(&mut a, &mut b, b_first).await, [next]);
    }
}

/// Deleting a list ends the repeats in it.
#[tokio::test]
async fn deleting_the_list_of_a_repeat_completed_elsewhere() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for b_first in [false, true] {
        let (mut a, mut b, id) = pair(&srv).await;
        let list = a.store.create_list("Home").await.unwrap();
        let to = MoveTo {
            list: list.clone(),
            parent: None,
            after: None,
        };
        a.store.move_task(id, to).await.unwrap();
        settle(&mut a, &mut b, b_first).await;
        a.store.delete_list(&list).await.unwrap();
        let next = b.complete(id).await;
        settle(&mut a, &mut b, b_first).await;
        assert_eq!(a.status(next), Some(TaskStatus::Deleted));
    }
}
