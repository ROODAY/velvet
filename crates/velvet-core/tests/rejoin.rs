//! The conflict-checked replay against plain sync, on a real velvet-server
//! (spec: accounts design, "Key rotation", "Other devices afterwards").
//!
//! Each case runs twice on a fresh account. `Plain`: device A's offline edits
//! sync normally; that is the reference. `Rejoin`: A's unsynced operations are
//! collected, its replica is replaced by a fresh pull of the server, the edits
//! are replayed with the conflict check, and it syncs. A rotation gives the
//! server a new history; a fresh replica of the same account stands in for it,
//! since the replay reads only the server's current records and A's unsynced
//! operations. Every case then compares the task on every device.
//!
//! Skipped locally when the binary is missing (`cargo build -p velvet-server`).
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use std::time::Duration;
use taskchampion::storage::inmemory::InMemoryStorage;
use velvet_core::rejoin;
use velvet_core::store::Store;
use velvet_core::sync::SyncConfig;
use velvet_core::test_support::{Account, VelvetServer, spawn_velvet_server};
use velvet_core::{ListKey, NewTask, TaskId, TaskPatch, TaskStatus, When};

const TZ: chrono_tz::Tz = chrono_tz::UTC;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Plain,
    Rejoin,
}

struct Device {
    store: Store<InMemoryStorage>,
    cfg: SyncConfig,
}

impl Device {
    async fn new(acct: &Account) -> Device {
        let mut d = Device {
            store: Store::open(InMemoryStorage::new(), TZ).await.unwrap(),
            cfg: acct.config(false),
        };
        d.sync().await;
        d
    }
    async fn sync(&mut self) {
        self.store.sync(&self.cfg).await.unwrap();
    }
    async fn add(&mut self, title: &str) -> TaskId {
        self.store
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: title.into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
                nag: None,
                priority: None,
                tags: vec![],
            })
            .await
            .unwrap()
    }
    async fn retitle(&mut self, id: TaskId, title: &str) {
        self.patch(
            id,
            TaskPatch {
                title: Some(title.into()),
                ..Default::default()
            },
        )
        .await;
    }
    async fn patch(&mut self, id: TaskId, p: TaskPatch) {
        self.store.update_task(id, p).await.unwrap();
    }
}

/// What a case compares: the task as Velvet shows it.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    title: String,
    details: String,
    status: TaskStatus,
    starred: bool,
    completed: bool,
    list: ListKey,
    when: Option<When>,
}

fn shown(d: &Device, id: TaskId) -> Option<Shown> {
    d.store.index().task(id).map(|t| Shown {
        title: t.title.clone(),
        details: t.details.clone(),
        status: t.status,
        starred: t.starred_at.is_some(),
        completed: t.completed_at.is_some(),
        list: t.list.clone(),
        when: t.when.clone(),
    })
}

/// `modified` has one-second resolution: edits that must be ordered are a
/// second apart.
async fn tick() {
    tokio::time::sleep(Duration::from_millis(1100)).await;
}

/// A fresh account with devices `a`, `b` and `c`, all synced.
struct World {
    acct: Account,
    a: Device,
    b: Device,
    c: Device,
    /// Records the replay changed (rejoin only).
    applied: usize,
    /// Records that lost an edit (rejoin only).
    left_out: usize,
}

impl World {
    async fn new(srv: &VelvetServer) -> World {
        let acct = Account::new(srv).await;
        let (a, b, c) = (
            Device::new(&acct).await,
            Device::new(&acct).await,
            Device::new(&acct).await,
        );
        World {
            acct,
            a,
            b,
            c,
            applied: 0,
            left_out: 0,
        }
    }

    /// Creates a task on `a` and syncs it everywhere.
    async fn task(&mut self, title: &str) -> TaskId {
        let id = self.a.add(title).await;
        self.converge().await;
        id
    }

    async fn converge(&mut self) {
        for _ in 0..2 {
            self.a.sync().await;
            self.b.sync().await;
            self.c.sync().await;
        }
    }

    /// Device A comes back online, then everyone syncs.
    async fn a_online(&mut self, mode: Mode) {
        match mode {
            Mode::Plain => self.a.sync().await,
            Mode::Rejoin => {
                let ops = self.a.store.unsynced_operations().await.unwrap();
                let edits = rejoin::collect(&ops);
                let mut fresh = Device::new(&self.acct).await;
                (self.applied, self.left_out) = fresh.store.replay(&edits).await.unwrap();
                fresh.sync().await;
                self.a = fresh;
            }
        }
        self.converge().await;
    }

    /// The tasks as every device shows them.
    fn shown(&self, ids: &[TaskId]) -> Vec<Vec<Option<Shown>>> {
        [&self.a, &self.b, &self.c]
            .iter()
            .map(|d| ids.iter().map(|id| shown(d, *id)).collect())
            .collect()
    }
}

type Outcome = Vec<Vec<Option<Shown>>>;

/// Runs `case` in both modes on fresh accounts of one server.
macro_rules! both {
    ($case:ident) => {{
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let plain = $case(&srv, Mode::Plain).await;
        let rejoin = $case(&srv, Mode::Rejoin).await;
        (plain, rejoin)
    }};
}

/// Every device agrees, and returns the first device's view of the first task.
fn agreed(out: &Outcome) -> Shown {
    assert!(out.iter().all(|d| d == &out[0]), "devices differ: {out:?}");
    out[0][0].clone().expect("the task exists")
}

async fn older_loses(srv: &VelvetServer, mode: Mode) -> (Outcome, usize, usize) {
    let mut w = World::new(srv).await;
    let id = w.task("orig").await;
    w.a.retitle(id, "from A").await;
    tick().await;
    w.b.retitle(id, "from B").await;
    w.b.sync().await;
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied, w.left_out)
}

#[tokio::test]
async fn older_offline_edit_loses_to_newer_elsewhere() {
    let ((plain, ..), (rejoin, applied, left_out)) = both!(older_loses);
    assert_eq!(agreed(&plain).title, "from B");
    assert_eq!(rejoin, plain);
    assert_eq!((applied, left_out), (0, 1));
}

async fn newer_wins(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    let id = w.task("orig").await;
    w.b.retitle(id, "from B").await;
    w.b.sync().await;
    tick().await;
    w.a.retitle(id, "from A").await;
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied)
}

#[tokio::test]
async fn newer_offline_edit_beats_older_elsewhere() {
    let ((plain, _), (rejoin, applied)) = both!(newer_wins);
    assert_eq!(agreed(&plain).title, "from A");
    assert_eq!(rejoin, plain);
    assert_eq!(applied, 1);
}

async fn other_property_of_deleted(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    let id = w.task("orig").await;
    w.a.retitle(id, "from A").await;
    tick().await;
    w.b.store.delete_task(id).await.unwrap();
    w.b.sync().await;
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied)
}

#[tokio::test]
async fn edit_on_another_property_of_a_task_deleted_elsewhere() {
    let ((plain, _), (rejoin, _)) = both!(other_property_of_deleted);
    let t = agreed(&plain);
    assert_eq!(
        (t.title.as_str(), t.status),
        ("from A", TaskStatus::Deleted)
    );
    assert_eq!(rejoin, plain);
}

async fn complete_vs_later_delete(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    let id = w.task("orig").await;
    w.a.store.complete(id).await.unwrap();
    tick().await;
    w.b.store.delete_task(id).await.unwrap();
    w.b.sync().await;
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied)
}

#[tokio::test]
async fn completion_against_a_later_delete() {
    let ((plain, _), (rejoin, _)) = both!(complete_vs_later_delete);
    assert_eq!(agreed(&plain).status, TaskStatus::Deleted);
    assert_eq!(rejoin, plain);
}

async fn third_device(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    let id = w.task("orig").await;
    w.a.retitle(id, "from A").await;
    tick().await;
    w.c.retitle(id, "from C").await;
    w.c.sync().await;
    // B (the device that would rotate) receives C's edit.
    w.b.sync().await;
    assert_eq!(shown(&w.b, id).unwrap().title, "from C");
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied)
}

#[tokio::test]
async fn older_edit_loses_to_a_third_devices_newer_edit_received_by_sync() {
    let ((plain, _), (rejoin, _)) = both!(third_device);
    assert_eq!(agreed(&plain).title, "from C");
    assert_eq!(rejoin, plain);
}

async fn untouched(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    let x = w.task("x").await;
    let y = w.task("y").await;
    w.a.retitle(x, "x from A").await;
    w.b.retitle(y, "y from B").await;
    w.b.store.complete(y).await.unwrap();
    w.b.sync().await;
    w.a_online(mode).await;
    (w.shown(&[y, x]), w.applied)
}

#[tokio::test]
async fn untouched_task_is_unchanged() {
    let ((plain, _), (rejoin, _)) = both!(untouched);
    let y = agreed(&plain);
    assert_eq!(
        (y.title.as_str(), y.status),
        ("y from B", TaskStatus::Completed)
    );
    assert_eq!(plain[0][1].as_ref().unwrap().title, "x from A");
    assert_eq!(rejoin, plain);
}

async fn created_offline(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    w.task("existing").await;
    // A list and a dated task in it, both made offline.
    let list = w.a.store.create_list("Errands").await.unwrap();
    let id = w.a.add("new offline").await;
    w.a.store
        .move_task(
            id,
            velvet_core::MoveTo {
                list,
                parent: None,
                after: None,
            },
        )
        .await
        .unwrap();
    w.a.patch(
        id,
        TaskPatch {
            details: Some("notes".into()),
            starred: Some(true),
            when: Some(Some(When::AllDay(
                chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(),
            ))),
            ..Default::default()
        },
    )
    .await;
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied)
}

#[tokio::test]
async fn task_created_offline_is_created() {
    let ((plain, _), (rejoin, applied)) = both!(created_offline);
    let t = agreed(&plain);
    assert_eq!(
        (t.title.as_str(), t.details.as_str(), t.starred),
        ("new offline", "notes", true)
    );
    assert_eq!(t.list, ListKey::Named("Errands".into()));
    assert!(t.when.is_some());
    assert_eq!(rejoin, plain);
    // The list and the task, at least (the list may also reorder others).
    assert!(applied >= 2, "{applied}");
}

async fn known_miss(srv: &VelvetServer, mode: Mode) -> (Outcome, usize) {
    let mut w = World::new(srv).await;
    let id = w.task("orig").await;
    w.b.retitle(id, "from B").await;
    w.b.sync().await;
    tick().await;
    w.a.retitle(id, "from A").await;
    tick().await;
    w.b.patch(
        id,
        TaskPatch {
            starred: Some(true),
            ..Default::default()
        },
    )
    .await;
    w.b.sync().await;
    w.a_online(mode).await;
    (w.shown(&[id]), w.applied)
}

/// The known miss (spec, Key rotation): another device edited the same property
/// before the offline edit, and a different property of that task after it.
/// Plain sync keeps the offline edit; rejoin keeps the other device's value.
/// If this starts matching plain sync, update the spec's table.
#[tokio::test]
async fn known_miss_other_property_edited_later() {
    let ((plain, _), (rejoin, _)) = both!(known_miss);
    let p = agreed(&plain);
    let r = agreed(&rejoin);
    assert_eq!((p.title.as_str(), p.starred), ("from A", true));
    assert_ne!(rejoin, plain);
    assert_eq!((r.title.as_str(), r.starred), ("from B", true));
}
