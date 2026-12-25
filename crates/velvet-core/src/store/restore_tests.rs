//! A server that lost what devices had synced (restored from a backup, or
//! emptied), and the devices that come back to it.

use crate::model::{ListKey, MoveTo, NewTask, TaskId, TaskPatch, TaskStatus};
use crate::store::Store;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use taskchampion::server::{
    AddVersionResult, GetVersionResult, HistorySegment, Server, Snapshot, SnapshotUrgency,
    VersionId,
};
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Error, Operation};
use uuid::Uuid;

type TcResult<T> = Result<T, Error>;
type Mem = Store<InMemoryStorage>;

/// What an account's server holds; a clone is a backup.
#[derive(Default, Clone)]
struct Held {
    versions: Vec<(VersionId, VersionId, HistorySegment)>,
    snapshot: Option<(VersionId, Snapshot)>,
}

#[derive(Default)]
struct State {
    held: Held,
    /// Whether it asks for and keeps snapshots.
    snapshots: bool,
    /// Uploads fail once this many more versions were taken, as when the
    /// device is stopped there.
    dies_after: Option<usize>,
    /// Takes the version it dies at all the same.
    loses_answer: bool,
    requests: usize,
}

/// Behaves as Velvet's server does for one account.
#[derive(Clone, Default)]
struct Cloud(Rc<RefCell<State>>);

impl Cloud {
    fn new(snapshots: bool) -> Cloud {
        let cloud = Cloud::default();
        cloud.0.borrow_mut().snapshots = snapshots;
        cloud
    }
    fn backup(&self) -> Held {
        self.0.borrow().held.clone()
    }
    fn restore(&self, backup: Held) {
        self.0.borrow_mut().held = backup;
    }
    fn server(&self) -> Box<dyn Server> {
        crate::sync::guarded(Box::new(self.clone()))
    }
    fn dies_after(&self, versions: Option<usize>) {
        self.0.borrow_mut().dies_after = versions;
    }
}

fn status(route: &str, code: &str) -> Error {
    Error::Server(format!("http://h/v1/client/{route} responded with {code}"))
}

#[async_trait::async_trait(?Send)]
impl Server for Cloud {
    async fn add_version(
        &mut self,
        parent: VersionId,
        seg: HistorySegment,
    ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
        let mut s = self.0.borrow_mut();
        s.requests += 1;
        let stopped = || status(&format!("add-version/{parent}"), "500 Stopped");
        let mut dies = false;
        let s = &mut *s;
        match &mut s.dies_after {
            Some(0) if s.loses_answer => dies = true,
            Some(0) => return Err(stopped()),
            Some(n) => *n -= 1,
            None => {}
        }
        if let Some((latest, ..)) = s.held.versions.last()
            && *latest != parent
        {
            let r = AddVersionResult::ExpectedParentVersion(*latest);
            return Ok((r, SnapshotUrgency::None));
        }
        let id = Uuid::new_v4();
        s.held.versions.push((id, parent, seg));
        if dies {
            return Err(stopped());
        }
        let urgency = match s.snapshots && s.held.snapshot.is_none() {
            true => SnapshotUrgency::High,
            false => SnapshotUrgency::None,
        };
        Ok((AddVersionResult::Ok(id), urgency))
    }
    async fn get_child_version(&mut self, parent: VersionId) -> TcResult<GetVersionResult> {
        let mut s = self.0.borrow_mut();
        s.requests += 1;
        let first = parent == crate::sync::FIRST_VERSION;
        let found = match first {
            true => s.held.versions.first(),
            false => s.held.versions.iter().find(|v| v.1 == parent),
        };
        if let Some((version_id, parent_version_id, seg)) = found.cloned() {
            return Ok(GetVersionResult::Version {
                version_id,
                parent_version_id,
                history_segment: seg,
            });
        }
        match s.held.versions.last() {
            Some((latest, ..)) if *latest != parent => {
                Err(status(&format!("get-child-version/{parent}"), "410 Gone"))
            }
            _ => Ok(GetVersionResult::NoSuchVersion),
        }
    }
    async fn add_snapshot(&mut self, v: VersionId, snapshot: Snapshot) -> TcResult<()> {
        self.0.borrow_mut().held.snapshot = Some((v, snapshot));
        Ok(())
    }
    async fn get_snapshot(&mut self) -> TcResult<Option<(VersionId, Snapshot)>> {
        Ok(self.0.borrow().held.snapshot.clone())
    }
    async fn latest_version_id(&mut self) -> TcResult<VersionId> {
        let mut s = self.0.borrow_mut();
        s.requests += 1;
        let Some((latest, ..)) = s.held.versions.last() else {
            return Ok(Uuid::nil());
        };
        if s.held.snapshot.is_none() && !s.held.versions[0].1.is_nil() {
            return Err(status("latest-version-id", "410 Gone"));
        }
        Ok(*latest)
    }
}

fn task(title: &str, list: &ListKey) -> NewTask {
    NewTask {
        list: list.clone(),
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
    }
}

fn title(t: &str) -> TaskPatch {
    TaskPatch {
        title: Some(t.into()),
        ..Default::default()
    }
}

async fn open() -> Mem {
    Store::open_bare(InMemoryStorage::new(), chrono_tz::UTC)
        .await
        .unwrap()
}

/// The next sync of a device that belongs to this account.
async fn sync(s: &mut Mem, cloud: &Cloud) -> crate::sync::SyncOutcome {
    s.sync_own_with(&mut cloud.server(), false).await.unwrap()
}

/// Every record with every property.
async fn records(s: &mut Mem) -> BTreeMap<Uuid, BTreeMap<String, String>> {
    let all = s.export_all().await.unwrap();
    all.into_iter()
        .map(|(u, p)| (u, p.into_iter().collect()))
        .collect()
}

fn titles(s: &Mem) -> Vec<String> {
    let mut t: Vec<String> = s
        .index()
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted)
        .map(|t| t.title.clone())
        .collect();
    t.sort();
    t
}

/// Two devices with `T1`, which is in the backup, and `T2`, which both synced
/// after it; `a` also has `T3`, not synced yet.
async fn t1_t2_t3(cloud: &Cloud) -> (Mem, Mem, Held) {
    let (mut a, mut b) = (open().await, open().await);
    a.add_task(task("T1", &ListKey::MyTasks)).await.unwrap();
    sync(&mut a, cloud).await;
    let backup = cloud.backup();
    a.add_task(task("T2", &ListKey::MyTasks)).await.unwrap();
    sync(&mut a, cloud).await;
    sync(&mut b, cloud).await;
    a.add_task(task("T3", &ListKey::MyTasks)).await.unwrap();
    (a, b, backup)
}

async fn assert_same(devices: &mut [&mut Mem], cloud: &Cloud) {
    // Once more each, so everybody has what the last one sent.
    for s in devices.iter_mut() {
        sync(s, cloud).await;
    }
    let mut fresh = open().await;
    sync(&mut fresh, cloud).await;
    let want = records(&mut fresh).await;
    for s in devices.iter_mut() {
        assert_eq!(records(s).await, want);
    }
}

#[tokio::test]
async fn a_restored_server_gets_back_what_it_lost() {
    for a_first in [true, false] {
        for snapshots in [false, true] {
            let cloud = Cloud::new(snapshots);
            let (mut a, mut b, backup) = t1_t2_t3(&cloud).await;
            cloud.restore(backup);
            if a_first {
                sync(&mut a, &cloud).await;
                sync(&mut b, &cloud).await;
            } else {
                sync(&mut b, &cloud).await;
                sync(&mut a, &cloud).await;
            }
            assert_same(&mut [&mut a, &mut b], &cloud).await;
            assert_eq!(titles(&a), ["T1", "T2", "T3"]);
        }
    }
}

#[tokio::test]
async fn an_emptied_account_is_filled_again() {
    for a_first in [true, false] {
        let cloud = Cloud::new(true);
        let (mut a, mut b, _) = t1_t2_t3(&cloud).await;
        cloud.restore(Held::default());
        // `b` has nothing to send: it must notice all the same.
        if a_first {
            assert_eq!(sync(&mut a, &cloud).await.put_back, 3);
            assert_eq!(sync(&mut b, &cloud).await.put_back, 0);
        } else {
            assert_eq!(sync(&mut b, &cloud).await.put_back, 2);
            sync(&mut a, &cloud).await;
        }
        assert_same(&mut [&mut a, &mut b], &cloud).await;
        assert_eq!(titles(&a), ["T1", "T2", "T3"]);
    }
}

/// TaskChampion sends at most about 1 MB in a version.
#[tokio::test]
async fn a_big_upload_stopped_halfway_goes_on() {
    let cloud = Cloud::new(false);
    let mut a = open().await;
    for n in 0..30 {
        let mut t = task(&format!("T{n}"), &ListKey::MyTasks);
        t.details = "x".repeat(100_000);
        a.add_task(t).await.unwrap();
    }
    cloud.dies_after(Some(1));
    assert!(a.sync_own_with(&mut cloud.server(), false).await.is_err());
    assert_eq!(cloud.backup().versions.len(), 1);
    cloud.dies_after(None);
    sync(&mut a, &cloud).await;
    let mut fresh = open().await;
    sync(&mut fresh, &cloud).await;
    assert_eq!(fresh.index().tasks.len(), 30);
}

fn id_of(s: &Mem, title: &str) -> TaskId {
    let found = s.index().tasks.values().find(|t| t.title == title);
    found.unwrap_or_else(|| panic!("no {title}")).id
}

fn at(s: &mut Mem, seconds: i64) {
    s.set_clock_offset(chrono::Duration::seconds(seconds));
}

/// Two devices with four tasks and a list, all in the backup.
async fn four_tasks(cloud: &Cloud) -> (Mem, Mem, ListKey, Held) {
    let (mut a, mut b) = (open().await, open().await);
    let list = a.create_list("Work").await.unwrap();
    for t in ["edit", "complete", "delete", "move"] {
        a.add_task(task(t, &ListKey::MyTasks)).await.unwrap();
    }
    sync(&mut a, cloud).await;
    sync(&mut b, cloud).await;
    (a, b, list, cloud.backup())
}

async fn change_all(s: &mut Mem, list: &ListKey) {
    s.update_task(id_of(s, "edit"), title("edited"))
        .await
        .unwrap();
    s.complete(id_of(s, "complete")).await.unwrap();
    s.delete_task(id_of(s, "delete")).await.unwrap();
    let to = MoveTo {
        list: list.clone(),
        parent: None,
        after: None,
    };
    s.move_task(id_of(s, "move"), to).await.unwrap();
}

fn assert_all_changed(s: &Mem, list: &ListKey) {
    assert_eq!(titles(s), ["complete", "edited", "move"]);
    let of = |t: &str| s.index().task(id_of(s, t)).unwrap().clone();
    assert_eq!(of("complete").status, TaskStatus::Completed);
    assert_eq!(of("delete").status, TaskStatus::Deleted);
    assert_eq!(of("move").list, *list);
}

#[tokio::test]
async fn changes_after_the_backup_come_back() {
    // Synced to both devices, to one of them, and not synced.
    for synced in [2, 1, 0] {
        for a_first in [true, false] {
            for emptied in [false, true] {
                let cloud = Cloud::new(false);
                let (mut a, mut b, list, backup) = four_tasks(&cloud).await;
                at(&mut a, 60);
                change_all(&mut a, &list).await;
                if synced > 0 {
                    sync(&mut a, &cloud).await;
                }
                if synced > 1 {
                    sync(&mut b, &cloud).await;
                }
                cloud.restore(if emptied { Held::default() } else { backup });
                if a_first {
                    sync(&mut a, &cloud).await;
                    sync(&mut b, &cloud).await;
                } else {
                    sync(&mut b, &cloud).await;
                    sync(&mut a, &cloud).await;
                }
                assert_same(&mut [&mut a, &mut b], &cloud).await;
                assert_all_changed(&b, &list);
            }
        }
    }
}

/// A device that synced before the backup goes on as usual, and its changes are
/// compared with those that come back by their times.
#[tokio::test]
async fn the_later_change_wins_whoever_comes_first() {
    for a_later in [true, false] {
        for a_first in [true, false] {
            let cloud = Cloud::new(false);
            let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
            let id = id_of(&a, "edit");
            at(&mut a, if a_later { 200 } else { 100 });
            at(&mut b, 150);
            a.update_task(id, title("from a")).await.unwrap();
            sync(&mut a, &cloud).await;
            // Another property, later than both: it mustn't decide.
            at(&mut a, 300);
            a.set_details(id, "a's details").await;
            sync(&mut a, &cloud).await;
            cloud.restore(backup);
            b.update_task(id, title("from b")).await.unwrap();
            if a_first {
                sync(&mut a, &cloud).await;
                sync(&mut b, &cloud).await;
            } else {
                sync(&mut b, &cloud).await;
                sync(&mut a, &cloud).await;
            }
            assert_same(&mut [&mut a, &mut b], &cloud).await;
            let t = a.index().task(id).unwrap();
            assert_eq!(t.title, if a_later { "from a" } else { "from b" });
            assert_eq!(t.details, "a's details");
        }
    }
}

impl Mem {
    async fn set_details(&mut self, id: TaskId, details: &str) {
        let patch = TaskPatch {
            details: Some(details.into()),
            ..Default::default()
        };
        self.update_task(id, patch).await.unwrap();
    }
}

/// What a device knew only as "unchanged by me" gives way to a change that was
/// made elsewhere, though the record was changed here later.
#[tokio::test]
async fn an_older_change_sent_after_the_restore_isnt_undone() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
    let id = id_of(&a, "edit");
    at(&mut b, 100);
    b.update_task(id, title("from b, offline")).await.unwrap();
    at(&mut a, 200);
    a.set_details(id, "later").await;
    sync(&mut a, &cloud).await;
    cloud.restore(backup);
    sync(&mut b, &cloud).await;
    sync(&mut a, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    let t = a.index().task(id).unwrap();
    assert_eq!((&*t.title, &*t.details), ("from b, offline", "later"));
}

/// The backup has a deletion that was undone since, and then made again: the
/// second one counts, whoever comes first.
#[tokio::test]
async fn the_same_change_made_again_later_counts() {
    for b_first in [false, true] {
        let cloud = Cloud::new(false);
        let (mut a, mut b, _, mut backup) = four_tasks(&cloud).await;
        let id = id_of(&a, "edit");
        for (seconds, name) in [(100, "x"), (200, "y"), (300, "x")] {
            at(&mut a, seconds);
            a.update_task(id, title(name)).await.unwrap();
            sync(&mut a, &cloud).await;
            match seconds {
                100 => backup = cloud.backup(),
                200 => {
                    sync(&mut b, &cloud).await;
                }
                _ => {}
            }
        }
        cloud.restore(backup);
        for s in if b_first {
            [&mut b, &mut a]
        } else {
            [&mut a, &mut b]
        } {
            sync(s, &cloud).await;
        }
        assert_same(&mut [&mut a, &mut b], &cloud).await;
        assert_eq!(b.index().task(id).unwrap().title, "x");
    }
}

/// A property that the server never had, and that was cleared after another
/// device got it, isn't brought back by that device.
#[tokio::test]
async fn a_cleared_property_stays_cleared() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, list, backup) = four_tasks(&cloud).await;
    let id = id_of(&a, "move");
    let to = |list: &ListKey| MoveTo {
        list: list.clone(),
        parent: None,
        after: None,
    };
    at(&mut a, 100);
    a.move_task(id, to(&list)).await.unwrap();
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    at(&mut a, 200);
    a.move_task(id, to(&ListKey::MyTasks)).await.unwrap();
    sync(&mut a, &cloud).await;
    cloud.restore(backup);
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    assert_eq!(b.index().task(id).unwrap().list, ListKey::MyTasks);
}

/// A task that one device blanked long after it was deleted, and another
/// un-deleted, keeps its text.
#[tokio::test]
async fn a_blanked_record_doesnt_blank_a_live_one() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
    let id = id_of(&a, "delete");
    at(&mut a, 100);
    a.delete_task(id).await.unwrap();
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    let all = a.replica.all_task_data().await.unwrap();
    let later = chrono::Utc::now() + chrono::Duration::days(200);
    let mut blank = super::blank_old_deleted(&all, later);
    blank.retain(|op| op.get_uuid() == Some(id.0));
    assert!(!blank.is_empty());
    a.replica.commit_operations(blank).await.unwrap();
    sync(&mut a, &cloud).await;

    let mut ops = taskchampion::Operations::new();
    let mut data = b.load_data(id.0).await.unwrap().unwrap();
    let when = chrono::Utc::now() + chrono::Duration::seconds(300);
    data.update("status", Some("pending".into()), &mut ops);
    data.update("modified", Some(crate::keys::encode_ts(when)), &mut ops);
    for op in &mut ops {
        if let Operation::Update { timestamp, .. } = op {
            *timestamp = when;
        }
    }
    b.replica.commit_operations(ops).await.unwrap();
    cloud.restore(backup);
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    assert_eq!(titles(&a), ["complete", "delete", "edit", "move"]);
}

/// A device that got everything from a snapshot has no history of its own.
#[tokio::test]
async fn a_device_that_started_from_a_snapshot() {
    for emptied in [true, false] {
        let cloud = Cloud::new(false);
        let (mut a, _, list, backup) = four_tasks(&cloud).await;
        at(&mut a, 60);
        change_all(&mut a, &list).await;
        cloud.0.borrow_mut().snapshots = true;
        a.add_task(task("last", &ListKey::MyTasks)).await.unwrap();
        sync(&mut a, &cloud).await;
        assert!(cloud.backup().snapshot.is_some());
        let mut c = open().await;
        sync(&mut c, &cloud).await;
        a.delete_task(id_of(&a, "last")).await.unwrap();
        cloud.restore(if emptied { Held::default() } else { backup });
        // Only `c` is left to bring it back.
        sync(&mut c, &cloud).await;
        assert_same(&mut [&mut c], &cloud).await;
        c.delete_task(id_of(&c, "last")).await.unwrap();
        assert_all_changed(&c, &list);
    }
}

/// Settings and list names are part of it.
#[tokio::test]
async fn lists_and_settings_come_back() {
    let cloud = Cloud::new(false);
    let mut a = Store::open(InMemoryStorage::new(), chrono_tz::UTC)
        .await
        .unwrap();
    sync(&mut a, &cloud).await;
    at(&mut a, 60);
    a.rename_list(&ListKey::MyTasks, "Inbox").await.unwrap();
    a.create_list("Work").await.unwrap();
    sync(&mut a, &cloud).await;
    cloud.restore(Held::default());
    // A new device gets there first, with settings of its own.
    let mut n = Store::open(InMemoryStorage::new(), chrono_tz::UTC)
        .await
        .unwrap();
    at(&mut n, 120);
    n.add_task(task("new", &ListKey::MyTasks)).await.unwrap();
    sync(&mut n, &cloud).await;
    sync(&mut a, &cloud).await;
    assert_same(&mut [&mut a, &mut n], &cloud).await;
    assert_eq!(n.index().meta.my_tasks_name.as_deref(), Some("Inbox"));
    assert_eq!(n.index().lists.len(), 1);
    assert_eq!(titles(&a), ["new"]);
}

/// Stopped at each request of the sync that puts things back.
#[tokio::test]
async fn stopped_halfway_it_goes_on() {
    for big in [false, true] {
        for stop in 0..3 {
            let cloud = Cloud::new(true);
            let (mut a, mut b, _) = t1_t2_t3(&cloud).await;
            if big {
                for n in 0..30 {
                    let mut t = task(&format!("big {n}"), &ListKey::MyTasks);
                    t.details = "x".repeat(100_000);
                    a.add_task(t).await.unwrap();
                }
            }
            cloud.restore(Held::default());
            cloud.dies_after(Some(stop));
            let out = a.sync_own_with(&mut cloud.server(), false).await;
            assert_eq!(out.is_err(), stop == 0 || big, "{stop} {big}: {out:?}");
            let before = titles(&a);
            if stop > 0 && !big {
                assert_eq!(out.unwrap().put_back, 3);
            }
            cloud.dies_after(None);
            // Another device fills in what it has meanwhile.
            sync(&mut b, &cloud).await;
            sync(&mut a, &cloud).await;
            assert_same(&mut [&mut a, &mut b], &cloud).await;
            assert_eq!(titles(&a), before);
            assert_eq!(titles(&a).len(), if big { 33 } else { 3 });
        }
    }
}

/// Another process (`velvet add`) may change the tasks while they are combined:
/// then nothing is committed, and it is worked out again.
#[tokio::test]
async fn a_change_made_meanwhile_isnt_lost() {
    let cloud = Cloud::new(false);
    let (mut a, ..) = t1_t2_t3(&cloud).await;
    let (unsynced, base) = a.unsynced_and_base().await.unwrap();
    let before = records(&mut a).await;
    for (unsynced, base) in [(vec![], base), (unsynced.clone(), Uuid::new_v4())] {
        let with = super::tap::Combine {
            base,
            unsynced,
            versions: vec![],
            give: vec![],
        };
        *a.seen.combine.lock().unwrap() = Some(with);
        let take = vec![Operation::Create {
            uuid: Uuid::new_v4(),
        }];
        assert!(a.replica.commit_operations(take).await.is_err());
        assert_eq!(records(&mut a).await, before);
    }
    assert_eq!(a.unsynced_and_base().await.unwrap(), (unsynced, base));
}

/// An idle sync asks one thing.
#[tokio::test]
async fn an_idle_sync_is_one_request() {
    let cloud = Cloud::new(true);
    let (mut a, ..) = t1_t2_t3(&cloud).await;
    sync(&mut a, &cloud).await;
    cloud.0.borrow_mut().requests = 0;
    let out = sync(&mut a, &cloud).await;
    assert!(!out.sent && !out.changed);
    assert_eq!(cloud.0.borrow().requests, 1);
}

/// Another account is never combined with: that is for a join to ask.
#[tokio::test]
async fn an_ordinary_sync_still_refuses() {
    let cloud = Cloud::new(false);
    let (mut a, _, backup) = t1_t2_t3(&cloud).await;
    let before = records(&mut a).await;
    for (held, kind) in [
        (backup, "history_mismatch"),
        (Held::default(), "unknown_account"),
    ] {
        cloud.restore(held.clone());
        let e = a.sync_with(&mut cloud.server(), false).await.unwrap_err();
        assert_eq!(e.kind(), kind);
        assert_eq!(cloud.backup().versions.len(), held.versions.len());
        assert_eq!(records(&mut a).await, before);
    }
}

// ---- a history whose start is missing: Taskwarrior goes on after the
// account's copy is gone, from the version it had ----

/// `tw` adds "from tw" to an emptied account, as Taskwarrior does.
async fn goes_on_midway(tw: &mut Mem, cloud: &Cloud, snapshot: bool) {
    cloud.restore(Held::default());
    cloud.0.borrow_mut().snapshots = snapshot;
    tw.add_task(task("from tw", &ListKey::MyTasks))
        .await
        .unwrap();
    let mut raw: Box<dyn Server> = Box::new(cloud.clone());
    tw.replica.sync(&mut raw, false).await.unwrap();
    let held = cloud.backup();
    assert!(!held.versions[0].1.is_nil());
    assert_eq!(held.snapshot.is_some(), snapshot);
    cloud.0.borrow_mut().snapshots = true;
}

#[tokio::test]
async fn a_device_comes_back_after_taskwarrior_went_on() {
    for snapshot in [true, false] {
        let cloud = Cloud::new(false);
        let (mut a, mut tw, _) = t1_t2_t3(&cloud).await;
        goes_on_midway(&mut tw, &cloud, snapshot).await;
        assert_eq!(sync(&mut a, &cloud).await.put_back > 0, !snapshot);
        // From here on a new device gets everything.
        assert!(cloud.backup().snapshot.is_some());
        assert_same(&mut [&mut a, &mut tw], &cloud).await;
        assert_eq!(titles(&a), ["T1", "T2", "T3", "from tw"]);
    }
}

/// Another base than Taskwarrior's: this device is ahead of it, or behind.
#[tokio::test]
async fn a_device_with_another_base_comes_back() {
    for snapshot in [true, false] {
        for ahead in [true, false] {
            let cloud = Cloud::new(false);
            let (mut a, mut tw, _) = t1_t2_t3(&cloud).await;
            let id = id_of(&a, "T1");
            let last = if ahead { &mut a } else { &mut tw };
            at(last, 100);
            last.update_task(id, title("T1, later")).await.unwrap();
            sync(last, &cloud).await;
            goes_on_midway(&mut tw, &cloud, snapshot).await;
            let out = a.sync_own_with(&mut cloud.server(), false).await;
            if !snapshot && !ahead {
                // What is missing is known only to Taskwarrior.
                let e = out.unwrap_err();
                assert!(crate::sync::is_incomplete(&e), "{e}");
                assert!(titles(&a).contains(&"T3".to_string()));
                // Its next change brings the snapshot, and all is well.
                tw.delete_task(id_of(&tw, "from tw")).await.unwrap();
                tw.add_task(task("from tw", &ListKey::MyTasks))
                    .await
                    .unwrap();
                let mut raw: Box<dyn Server> = Box::new(cloud.clone());
                tw.replica.sync(&mut raw, false).await.unwrap();
                sync(&mut a, &cloud).await;
            } else {
                out.unwrap();
            }
            assert_same(&mut [&mut a, &mut tw], &cloud).await;
            assert_eq!(titles(&a), ["T1, later", "T2", "T3", "from tw"]);
        }
    }
}

#[tokio::test]
async fn a_new_device_doesnt_take_part_of_an_account_for_all_of_it() {
    let cloud = Cloud::new(false);
    let (_, mut tw, _) = t1_t2_t3(&cloud).await;
    goes_on_midway(&mut tw, &cloud, false).await;
    let mut n = open().await;
    for own in [false, true] {
        let e = match own {
            false => n.sync_with(&mut cloud.server(), false).await,
            true => n.sync_own_with(&mut cloud.server(), false).await,
        };
        assert!(crate::sync::is_incomplete(&e.unwrap_err()));
        assert!(n.index().tasks.is_empty());
    }
}

/// Velvet itself never goes on midway, wherever it is stopped.
#[tokio::test]
async fn velvet_always_starts_from_the_start() {
    for stop in 0..4 {
        let cloud = Cloud::new(true);
        let (mut a, ..) = t1_t2_t3(&cloud).await;
        for n in 0..30 {
            let mut t = task(&format!("big {n}"), &ListKey::MyTasks);
            t.details = "x".repeat(100_000);
            a.add_task(t).await.unwrap();
        }
        cloud.restore(Held::default());
        cloud.dies_after(Some(stop));
        let _ = a.sync_own_with(&mut cloud.server(), false).await;
        let held = cloud.backup();
        assert!(held.versions.first().is_none_or(|v| v.1.is_nil()));
    }
}

/// Another device's upload comes between the parts of a big one.
#[tokio::test]
async fn a_big_change_meets_another_devices() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, ..) = four_tasks(&cloud).await;
    let (edit, complete) = (id_of(&a, "edit"), id_of(&a, "complete"));
    at(&mut a, 50);
    for n in 0..20 {
        let mut t = task(&format!("big {n}"), &ListKey::MyTasks);
        t.details = "x".repeat(100_000);
        a.add_task(t).await.unwrap();
    }
    // In the second part, and one is older than the other device's.
    a.update_task(edit, title("a, older")).await.unwrap();
    at(&mut a, 150);
    a.update_task(complete, title("a, later")).await.unwrap();
    at(&mut b, 100);
    b.update_task(edit, title("b, later")).await.unwrap();
    b.update_task(complete, title("b, older")).await.unwrap();
    sync(&mut b, &cloud).await;
    sync(&mut a, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    assert_eq!(a.index().task(edit).unwrap().title, "b, later");
    assert_eq!(a.index().task(complete).unwrap().title, "a, later");
}

// ---- at random ----

/// Reproducible, and enough for a test.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 20) as usize % sides
    }
}

/// Every change made anywhere, in the order of the clock.
#[derive(Default)]
struct Ledger(HashMap<(TaskId, &'static str), Vec<String>>);

impl Ledger {
    fn note(&mut self, s: &Mem, id: TaskId, before: Option<[(&'static str, String); 3]>) {
        let now = fields(s, id);
        for (n, (field, value)) in now.into_iter().enumerate() {
            if before.as_ref().is_none_or(|b| b[n].1 != value) {
                self.0.entry((id, field)).or_default().push(value);
            }
        }
    }
}

fn fields(s: &Mem, id: TaskId) -> [(&'static str, String); 3] {
    let t = s.index().task(id).unwrap();
    [
        ("title", t.title.clone()),
        ("status", format!("{:?}", t.status)),
        ("list", format!("{:?}", t.list)),
    ]
}

/// The fields whose change on this device its next sync drops, with its time:
/// TaskChampion does so when another device's change to the same value arrives
/// by an ordinary sync.
async fn note_drops(s: &mut Mem, cloud: &Cloud, drops: &mut HashSet<(TaskId, &'static str)>) {
    let (unsynced, base) = s.unsynced_and_base().await.unwrap();
    let held = cloud.backup().versions;
    let new = match held.iter().position(|(id, _, _)| *id == base) {
        Some(at) => &held[at + 1..],
        None if base.is_nil() => &held[..],
        None => return,
    };
    let mut arrive = HashSet::new();
    for (_, _, segment) in new {
        let v: serde_json::Value = serde_json::from_slice(segment).unwrap();
        for op in v["operations"].as_array().unwrap() {
            let u = &op["Update"];
            arrive.insert((
                u["uuid"].to_string(),
                u["property"].to_string(),
                u["value"].to_string(),
            ));
        }
    }
    for op in unsynced {
        let Operation::Update {
            uuid,
            property,
            value,
            ..
        } = op
        else {
            continue;
        };
        let json = |v: serde_json::Value| v.to_string();
        let key = (
            json(serde_json::json!(uuid)),
            json(serde_json::json!(property)),
            json(serde_json::json!(value)),
        );
        let field = match &*property {
            "description" => "title",
            "status" => "status",
            "project" => "list",
            _ => continue,
        };
        if arrive.contains(&key) {
            drops.insert((TaskId(uuid), field));
        }
    }
}

/// Returns how many deleted tasks came back, with snapshots.
async fn one_run(seed: u64, snapshots: bool) -> usize {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let cloud = Cloud::new(snapshots);
    let mut ledger = Ledger::default();
    let mut drops = HashSet::new();
    let mut devices = vec![open().await, open().await, open().await];
    let work = devices[0].create_list("Work").await.unwrap();
    sync(&mut devices[0], &cloud).await;
    for s in &mut devices[1..] {
        sync(s, &cloud).await;
    }
    let mut backup = cloud.backup();
    let mut disasters = 0;
    for step in 1..=70 {
        if devices.len() < 5 && dice.roll(30) == 0 {
            let mut n = open().await;
            sync(&mut n, &cloud).await;
            // An emptied account has no list until somebody comes back.
            if n.index().lists.len() == 1 {
                devices.push(n);
            }
        }
        let n = dice.roll(devices.len());
        let s = &mut devices[n];
        at(s, step * 10);
        let ids: Vec<TaskId> = {
            let mut ids: Vec<TaskId> = s.index().tasks.keys().copied().collect();
            ids.sort_by_key(|id| id.0);
            ids
        };
        match dice.roll(16) {
            0..3 => {
                let list = [ListKey::MyTasks, work.clone()][dice.roll(2)].clone();
                // From the dice too, so that a seed repeats a run exactly.
                let id = TaskId(Uuid::from_u64_pair(dice.0, step as u64));
                let new = task(&format!("new at {step}"), &list);
                s.add_task_as(id, new).await.unwrap();
                ledger.note(s, id, None);
            }
            what @ 3..10 if !ids.is_empty() => {
                let id = ids[dice.roll(ids.len())];
                let before = fields(s, id);
                let t = s.index().task(id).unwrap().clone();
                if t.status == TaskStatus::Deleted {
                    continue;
                }
                let _ = match what {
                    3..6 => {
                        s.update_task(id, title(&format!("changed at {step}")))
                            .await
                    }
                    6 => s.complete(id).await.map(|_| ()),
                    7 => s.uncomplete(id).await,
                    8 => s.delete_task(id).await,
                    _ => {
                        let list = match t.list == work {
                            true => ListKey::MyTasks,
                            false => work.clone(),
                        };
                        let to = MoveTo {
                            list,
                            parent: None,
                            after: None,
                        };
                        s.move_task(id, to).await
                    }
                };
                ledger.note(s, id, Some(before));
            }
            10..13 => {
                note_drops(s, &cloud, &mut drops).await;
                sync(s, &cloud).await;
            }
            13 => {
                // Stopped, before the server got it or before the answer.
                note_drops(s, &cloud, &mut drops).await;
                cloud.dies_after(Some(0));
                cloud.0.borrow_mut().loses_answer = dice.roll(2) == 0;
                let _ = s.sync_own_with(&mut cloud.server(), false).await;
                cloud.dies_after(None);
                cloud.0.borrow_mut().loses_answer = false;
            }
            14 if dice.roll(2) == 0 => backup = cloud.backup(),
            15 if step > 15 && disasters < 3 && dice.roll(3) == 0 => {
                disasters += 1;
                cloud.restore(match dice.roll(2) {
                    0 => Held::default(),
                    _ => backup.clone(),
                });
            }
            _ => {}
        }
    }
    // One more, so that every run has one, and everybody comes back.
    cloud.restore(match dice.roll(2) {
        0 => Held::default(),
        _ => backup,
    });
    for _ in 0..2 {
        let mut order: Vec<usize> = (0..devices.len()).collect();
        while !order.is_empty() {
            let n = order.swap_remove(dice.roll(order.len()));
            note_drops(&mut devices[n], &cloud, &mut drops).await;
            sync(&mut devices[n], &cloud).await;
        }
    }
    let mut fresh = open().await;
    sync(&mut fresh, &cloud).await;
    let want = records(&mut fresh).await;
    for (n, s) in devices.iter_mut().enumerate() {
        assert_eq!(records(s).await, want, "seed {seed}: device {n} differs");
    }
    let mut back = 0;
    for ((id, field), values) in &ledger.0 {
        let Some(_) = fresh.index().task(*id) else {
            panic!("seed {seed}: {values:?} is lost");
        };
        let got = fields(&fresh, *id);
        let got = &got.iter().find(|(f, _)| f == field).unwrap().1;
        let last = values.last().unwrap();
        if !snapshots && !drops.contains(&(*id, *field)) {
            assert_eq!(got, last, "seed {seed}: {field} of {values:?}");
        } else {
            assert!(values.contains(got), "seed {seed}: {field} of {values:?}");
        }
        back += usize::from(snapshots && *field == "status" && last == "Deleted" && got != last);
    }
    back
}

/// Devices edit, sync, stop halfway and come back in any order, to a server
/// that lost some or all it had: they end up the same, with every task, and
/// with the last change made to each.
#[tokio::test]
async fn nothing_is_lost_at_random() {
    let seeds: Option<u64> = std::env::var("VELVET_RESTORE_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok());
    let seeds = seeds.unwrap_or(300);
    let mut back = 0;
    for seed in 1..=seeds {
        one_run(seed, false).await;
        back += one_run(seed, true).await;
    }
    // A device that started from a snapshot doesn't know when each property
    // was changed, only when the record was. Then a deletion can look older
    // than it is.
    assert!(back * 100 <= seeds as usize, "{back} of {seeds}");
}
