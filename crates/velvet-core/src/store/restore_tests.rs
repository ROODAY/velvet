//! A server that lost what devices had synced (restored from a backup, or
//! emptied), and the devices that come back to it.

use crate::keys::{MODIFIED, STATUS};
use crate::model::TaskStatus;
use crate::model::{Freq, ListKey, MoveTo, NewTask, RepeatEnd, RepeatRule, TaskId, TaskPatch};
use crate::store::{How, Store};
use crate::sync::{Connection, SyncConfig};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use taskchampion::server::{
    AddVersionResult, GetVersionResult, HistorySegment, Server, Snapshot, SnapshotUrgency,
    VersionId,
};
use taskchampion::storage::Storage;
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Error, Operation, Operations};
use uuid::Uuid;

type TcResult<T> = Result<T, Error>;
type Mem = Store<InMemoryStorage>;

/// What an account's server holds; a clone is a backup.
#[derive(Default, Clone)]
pub(super) struct Held {
    /// Its client id, which a new key changes.
    pub(super) account: Uuid,
    pub(super) versions: Vec<(VersionId, VersionId, HistorySegment)>,
    pub(super) snapshot: Option<(VersionId, Snapshot)>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) held: Held,
    /// Whether it asks for and keeps snapshots.
    snapshots: bool,
    /// Uploads fail once this many more versions were taken, as when the
    /// device is stopped there.
    pub(super) dies_after: Option<usize>,
    /// Takes the version it dies at all the same.
    pub(super) loses_answer: bool,
    /// What it holds from the next upload on: another device was faster.
    pub(super) meanwhile: Option<Held>,
    /// Reads fail once this many more were answered.
    pub(super) unread_after: Option<usize>,
    requests: usize,
}

/// Behaves as Velvet's server does for one account.
#[derive(Clone, Default)]
pub(super) struct Cloud(pub(super) Rc<RefCell<State>>);

impl Cloud {
    pub(super) fn new(snapshots: bool) -> Cloud {
        let cloud = Cloud::default();
        cloud.0.borrow_mut().snapshots = snapshots;
        cloud
    }
    pub(super) fn backup(&self) -> Held {
        self.0.borrow().held.clone()
    }
    pub(super) fn restore(&self, backup: Held) {
        self.0.borrow_mut().held = backup;
    }
    pub(super) fn empty(&self) {
        let account = self.0.borrow().held.account;
        self.restore(Held {
            account,
            ..Default::default()
        });
    }
    pub(super) fn server(&self) -> Box<dyn Server> {
        crate::sync::guarded(Box::new(self.clone()))
    }
    pub(super) fn dies_after(&self, versions: Option<usize>) {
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
        if let Some(held) = s.meanwhile.take() {
            s.held = held;
        }
        let stopped = || status(&format!("add-version/{parent}"), "500 Stopped");
        let mut dies = false;
        let s = &mut *s;
        match &mut s.dies_after {
            Some(0) if s.loses_answer => dies = true,
            Some(0) => return Err(stopped()),
            Some(n) => *n -= 1,
            None => {}
        }
        let latest = s.held.versions.last().map_or(Uuid::nil(), |v| v.0);
        if latest != parent {
            let r = AddVersionResult::ExpectedParentVersion(latest);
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
        match &mut s.unread_after {
            Some(0) => {
                return Err(status(
                    &format!("get-child-version/{parent}"),
                    "500 Stopped",
                ));
            }
            Some(n) => *n -= 1,
            None => {}
        }
        let found = s.held.versions.iter().find(|v| v.1 == parent);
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
        Ok(s.held.versions.last().map_or(Uuid::nil(), |v| v.0))
    }
}

pub(super) fn task(title: &str, list: &ListKey) -> NewTask {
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

pub(super) fn title(t: &str) -> TaskPatch {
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

/// The next sync of a device that belongs to this account, and what it reads
/// afterwards.
async fn sync(s: &mut Mem, cloud: &Cloud) -> crate::sync::SyncOutcome {
    let out = s.sync_own_with(&mut cloud.server(), false).await.unwrap();
    while s.gap.is_some() {
        let server = &mut cloud.server();
        s.read_earlier_from(server, 3).await.unwrap();
    }
    out
}

/// Moves the account of `cloud` to a new client id with all that it has, as
/// [`crate::rotation::prepare`] does it.
async fn new_key(cloud: &Cloud, id: Uuid) {
    let history = crate::restore::fetch(&mut *cloud.server()).await.unwrap();
    upload(history.operations(), &[cloud.backup().account], cloud, id).await;
}

/// The same with what `s` has, which had the account under `has`, as
/// [`crate::rotation::put_back`] does it.
async fn put_back(s: &mut Mem, has: Uuid, cloud: &Cloud, id: Uuid) {
    let all = s.everything().await.unwrap();
    upload(all, &[cloud.backup().account, has], cloud, id).await;
}

async fn upload(ops: Operations, before: &[Uuid], cloud: &Cloud, id: Uuid) {
    let renewed = Cloud::new(cloud.0.borrow().snapshots);
    let before: Vec<_> = before.iter().map(|from| (*from, id)).collect();
    let server = &mut renewed.server();
    crate::rotation::upload(ops, &before, server).await.unwrap();
    cloud.restore(Held {
        account: id,
        ..renewed.backup()
    });
}

/// Whether `s`, which had the account under `has`, may go on with the one that
/// `cloud` has now without a question, as [`crate::engine`] decides it.
async fn is_own(s: &mut Mem, has: Uuid, cloud: &Cloud) -> bool {
    let now = cloud.backup().account;
    let there = crate::join::probe_remote_on(&mut cloud.server()).await;
    let last = (!has.is_nil()).then_some(has);
    let there = there.unwrap().renewed;
    last.is_none() || s.is_own(now, last, &there).await.unwrap()
}

/// [`Store::upload`] to the account of `cloud`.
async fn upload_all(s: &mut Mem, cloud: &Cloud) -> crate::Result<crate::sync::SyncOutcome> {
    s.syncs_with(Some(cloud.backup().account));
    s.sync_how(&mut cloud.server(), false, How::Upload).await
}

async fn sync_in_turn(a: &mut Mem, b: &mut Mem, a_first: bool, cloud: &Cloud) {
    for s in if a_first { [a, b] } else { [b, a] } {
        sync(s, cloud).await;
    }
}

/// Every record with every property.
pub(super) async fn records<S: Storage>(
    s: &mut Store<S>,
) -> BTreeMap<Uuid, BTreeMap<String, String>> {
    let all = s.export_all().await.unwrap();
    all.into_iter()
        .map(|(u, p)| (u, p.into_iter().collect()))
        .collect()
}

pub(super) fn titles<S: Storage>(s: &Store<S>) -> Vec<String> {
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

pub(super) fn id_of<S: Storage>(s: &Store<S>, title: &str) -> TaskId {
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
                sync_in_turn(&mut a, &mut b, a_first, &cloud).await;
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
            sync_in_turn(&mut a, &mut b, a_first, &cloud).await;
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
        sync_in_turn(&mut a, &mut b, !b_first, &cloud).await;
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

/// One device brings a deleted task back; another, that hasn't heard of it,
/// empties it as deleted long ago. It keeps its text, whoever comes first, with
/// and without a restore.
#[tokio::test]
async fn emptying_meets_a_revive() {
    for a_first in [true, false] {
        for restored in [false, true] {
            let cloud = Cloud::new(false);
            let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
            let id = id_of(&a, "delete");
            at(&mut b, 100);
            b.delete_task(id).await.unwrap();
            sync(&mut b, &cloud).await;
            sync(&mut a, &cloud).await;
            at(&mut b, 200);
            assert!(b.undo().await.unwrap());
            if restored {
                cloud.restore(backup);
            }
            // Two hundred days on, as if opened then.
            at(&mut a, 200 * 86_400);
            a.blank_due = true;
            sync_in_turn(&mut a, &mut b, a_first, &cloud).await;
            assert_same(&mut [&mut a, &mut b], &cloud).await;
            assert_eq!(titles(&a), ["complete", "delete", "edit", "move"]);
        }
    }
}

/// Emptied only after a sync, which may bring it back.
#[cfg(feature = "native")]
#[tokio::test]
async fn an_old_deleted_task_is_emptied_after_a_sync() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, ..) = four_tasks(&cloud).await;
    let (id, other) = (id_of(&a, "delete"), id_of(&a, "move"));
    for id in [id, other] {
        a.delete_task(id).await.unwrap();
    }
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    let dir = tempfile::tempdir().unwrap();
    let open = |dir: std::path::PathBuf| async {
        let mode = taskchampion::storage::AccessMode::ReadWrite;
        taskchampion::SqliteStorage::new(dir, mode, true)
            .await
            .unwrap()
    };
    let path = dir.path().to_path_buf();
    let mut s = Store::open_bare(open(path.clone()).await, chrono_tz::UTC)
        .await
        .unwrap();
    let old = chrono::Utc::now() - chrono::Duration::days(181);
    let mut ops = taskchampion::Operations::new();
    for id in [id, other] {
        let mut data = a.load_data(id.0).await.unwrap().unwrap();
        data.update(MODIFIED, Some(crate::keys::encode_ts(old)), &mut ops);
    }
    a.replica.commit_operations(ops).await.unwrap();
    sync(&mut a, &cloud).await;
    s.sync_own_with(&mut cloud.server(), false).await.unwrap();
    drop(s);
    // Another device brings one back meanwhile.
    b.undo().await.unwrap();
    let mut ops = b.begin();
    let mut data = b.load_data(id.0).await.unwrap().unwrap();
    data.update(STATUS, Some("pending".into()), &mut ops);
    b.commit(ops).await.unwrap();
    sync(&mut b, &cloud).await;
    let mut s = Store::open(open(path).await, chrono_tz::UTC).await.unwrap();
    let title = |s: &Store<_>, id: TaskId| s.index().task(id).map(|t| t.title.clone());
    assert_eq!(title(&s, other).as_deref(), Some("move"));
    s.sync_own_with(&mut cloud.server(), false).await.unwrap();
    assert_eq!(title(&s, id).as_deref(), Some("delete"));
    assert_ne!(title(&s, other).as_deref(), Some("move"));
    // Sent at once, and not something to undo.
    assert_eq!(s.num_local_operations().await.unwrap(), 0);
    assert!(!s.undo().await.unwrap());
}

/// The journal of `a` was lost, or has a hole, or starts midway. What it no
/// longer knows is read again: its last change still wins over an older one.
#[tokio::test]
async fn a_damaged_journal_is_read_again() {
    for damage in ["none", "lost", "hole", "midway", "end"] {
        let cloud = Cloud::new(false);
        let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
        let id = id_of(&a, "edit");
        for (seconds, name) in [(150, "y"), (200, "edit")] {
            at(&mut a, seconds);
            a.update_task(id, title(name)).await.unwrap();
            sync(&mut a, &cloud).await;
        }
        a.complete(id_of(&a, "complete")).await.unwrap();
        sync(&mut a, &cloud).await;
        {
            let mut entries = a.journal_new();
            let n = entries.len();
            match damage {
                "lost" => entries.clear(),
                "hole" => drop(entries.drain(n - 3..n - 1)),
                "midway" => drop(entries.drain(..n - 1)),
                "end" => drop(entries.pop()),
                _ => {}
            }
        }
        // As when it is opened again.
        a.noted_to = None;
        sync(&mut a, &cloud).await;
        at(&mut b, 100);
        b.update_task(id, title("older")).await.unwrap();
        cloud.restore(backup);
        sync_in_turn(&mut a, &mut b, false, &cloud).await;
        assert_same(&mut [&mut a, &mut b], &cloud).await;
        assert_eq!(b.index().task(id).unwrap().title, "edit", "{damage}");
    }
}

/// Before the versions are read again, a value that the server had before its
/// own is the older one, though the record was changed later.
#[tokio::test]
async fn an_unknown_time_gives_way_to_what_replaced_it() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
    let id = id_of(&a, "edit");
    at(&mut a, 200);
    let star = TaskPatch {
        starred: Some(true),
        ..Default::default()
    };
    a.update_task(id, star).await.unwrap();
    sync(&mut a, &cloud).await;
    a.journal_new().clear();
    a.noted_to = None;
    cloud.restore(backup);
    at(&mut b, 100);
    b.update_task(id, title("by b")).await.unwrap();
    sync(&mut b, &cloud).await;
    sync(&mut a, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    let task = a.index().task(id).unwrap();
    assert_eq!(
        (task.title.as_str(), task.starred_at.is_some()),
        ("by b", true)
    );
}

/// A restored server and a task that Taskwarrior purged after the backup, which
/// another device still has. Also when the key was replaced since and the server
/// has the account as it was before.
#[tokio::test]
async fn a_task_purged_after_the_backup() {
    let (old, new) = (Uuid::from_u128(1), Uuid::from_u128(2));
    for case in 0..8 {
        let [a_first, emptied, renewed] = [1, 2, 4].map(|bit| case & bit != 0);
        let cloud = Cloud::new(true);
        let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
        for e in a.journal_new().iter_mut() {
            e.account = Some(old);
        }
        a.syncs_with(Some(old));
        at(&mut a, 60);
        for t in ["delete", "move"] {
            a.delete_task(id_of(&a, t)).await.unwrap();
        }
        a.add_task(task("T2", &ListKey::MyTasks)).await.unwrap();
        let purged = id_of(&a, "move").0;
        sync(&mut a, &cloud).await;
        let mut purge = Operations::new();
        let data = a.load_data(purged).await.unwrap();
        data.unwrap().delete(&mut purge);
        a.commit_as_is(purge).await.unwrap();
        sync(&mut a, &cloud).await;
        at(&mut a, 80);
        if renewed {
            new_key(&cloud, new).await;
            a.syncs_with(Some(new));
            sync(&mut a, &cloud).await;
        }
        a.add_task(task("T3", &ListKey::MyTasks)).await.unwrap();
        sync(&mut a, &cloud).await;

        at(&mut b, 90);
        b.add_task(task("from b", &ListKey::MyTasks)).await.unwrap();
        cloud.restore(if emptied { Held::default() } else { backup });
        a.syncs_with(Some(old));
        sync_in_turn(&mut a, &mut b, a_first, &cloud).await;
        assert_same(&mut [&mut a, &mut b], &cloud).await;
        let want = ["T2", "T3", "complete", "edit", "from b"];
        assert_eq!(titles(&a), want, "{a_first} {emptied} {renewed}");
    }
}

/// A device that took the tasks of an account in place of its own hasn't deleted
/// them: they stay where it had them.
#[tokio::test]
async fn what_a_device_gave_up_isnt_deleted() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, ..) = four_tasks(&cloud).await;
    let other = Cloud::new(false);
    a.syncs_with(Some(Uuid::from_u128(1)));
    sync(&mut a, &cloud).await;
    let mut known = a.journal_new().clone();
    known
        .iter_mut()
        .for_each(|e| e.account = Some(Uuid::from_u128(1)));
    let mut a = open().await;
    a.add_task(task("other", &ListKey::MyTasks)).await.unwrap();
    *a.journal_new() = known;
    a.syncs_with(Some(Uuid::from_u128(2)));
    sync(&mut a, &other).await;
    a.syncs_with(Some(Uuid::from_u128(1)));
    sync(&mut a, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    let want = ["complete", "delete", "edit", "move", "other"];
    assert_eq!(titles(&a), want);
}

/// What a device did offline meets what others did before the key was replaced:
/// as if it hadn't been.
#[tokio::test]
async fn offline_changes_meet_a_new_key() {
    for renewed in [false, true] {
        let cloud = Cloud::new(true);
        let (mut a, mut b, _, _) = four_tasks(&cloud).await;
        let ids = ["edit", "complete", "move", "delete"].map(|t| id_of(&a, t));
        let [older, newer, deleted, starred] = ids;
        at(&mut b, 100);
        b.update_task(older, title("older by b")).await.unwrap();
        b.complete(deleted).await.unwrap();
        b.update_task(starred, title("by b")).await.unwrap();
        at(&mut b, 300);
        b.update_task(newer, title("newer by b")).await.unwrap();
        at(&mut a, 50);
        a.update_task(starred, title("by a")).await.unwrap();
        at(&mut a, 200);
        a.update_task(older, title("newer by a")).await.unwrap();
        a.update_task(newer, title("older by a")).await.unwrap();
        a.delete_task(deleted).await.unwrap();
        // Another property, after the one that `b` changed too.
        let star = TaskPatch {
            starred: Some(true),
            ..Default::default()
        };
        a.update_task(starred, star).await.unwrap();
        sync(&mut a, &cloud).await;
        if renewed {
            new_key(&cloud, Uuid::from_u128(2)).await;
        }
        let out = sync(&mut b, &cloud).await;
        if renewed {
            assert_eq!((out.put_back, out.left_out), (2, 2));
        }
        assert_same(&mut [&mut a, &mut b], &cloud).await;
        assert_eq!(titles(&a), ["by b", "newer by a", "newer by b"]);
        assert!(a.index().task(starred).unwrap().starred_at.is_some());
    }
}

/// The clocks of two devices differ. A change made after another one was seen
/// counts, whatever the times say, also when the key was replaced in between.
#[tokio::test]
async fn clocks_that_differ_meet_a_new_key() {
    for renewed in [false, true] {
        let cloud = Cloud::new(true);
        let (mut a, mut b, ..) = four_tasks(&cloud).await;
        let ids = ["edit", "complete", "move"].map(|t| id_of(&a, t));
        let [seen, unsent, again] = ids;
        at(&mut b, 300);
        b.update_task(seen, title("1")).await.unwrap();
        b.update_task(again, title("x")).await.unwrap();
        sync(&mut b, &cloud).await;
        sync(&mut a, &cloud).await;
        at(&mut a, 240);
        a.update_task(again, title("y")).await.unwrap();
        at(&mut a, 250);
        a.update_task(seen, title("2")).await.unwrap();
        a.update_task(again, title("x")).await.unwrap();
        a.update_task(unsent, title("3")).await.unwrap();
        sync(&mut a, &cloud).await;
        let mut c = open().await;
        sync(&mut c, &cloud).await;
        // Not sent yet, and the clock is behind.
        at(&mut c, 200);
        c.update_task(unsent, title("4")).await.unwrap();
        at(&mut c, 270);
        c.update_task(again, title("z")).await.unwrap();
        if renewed {
            new_key(&cloud, Uuid::from_u128(2)).await;
        }
        sync(&mut b, &cloud).await;
        sync(&mut c, &cloud).await;
        assert_same(&mut [&mut a, &mut b, &mut c], &cloud).await;
        assert_eq!(titles(&a), ["2", "4", "delete", "z"], "{renewed}");
    }
}

/// The server was swapped for a backup without the version that a device started
/// from: reading what came before that ends.
#[tokio::test]
async fn reading_a_history_that_doesnt_lead_there_ends() {
    let cloud = Cloud::new(false);
    let (mut a, ..) = four_tasks(&cloud).await;
    for n in 0..5 {
        a.set_details(id_of(&a, "edit"), &format!("{n}")).await;
        sync(&mut a, &cloud).await;
    }
    let backup = cloud.backup();
    cloud.0.borrow_mut().snapshots = true;
    a.set_details(id_of(&a, "edit"), "last").await;
    sync(&mut a, &cloud).await;
    let mut c = open().await;
    let server = &mut cloud.server();
    c.sync_own_with(server, false).await.unwrap();
    // Some of it was read before.
    c.read_earlier_from(server, 2).await.unwrap();
    let (from, to) = c.gap.unwrap();
    assert!(!from.is_nil());
    let whole = cloud.backup();
    cloud.restore(backup.clone());
    cloud.0.borrow_mut().requests = 0;
    for _ in 0..50 {
        c.read_earlier_from(server, 2).await.unwrap();
    }
    assert_eq!(c.gap, None);
    assert!(cloud.0.borrow().requests < 12);
    // The server is as before: it is read after the next sync, also when what
    // was read isn't from there.
    cloud.restore(whole);
    c.sync_own_with(server, false).await.unwrap();
    assert!(c.gap.is_some());
    c.gap = Some((Uuid::from_u128(9), to));
    while c.gap.is_some() {
        c.read_earlier_from(server, 2).await.unwrap();
    }
    assert!(known(&mut c).await.1.is_whole());
    cloud.restore(backup);
    // The next sync finds out, and has it all.
    sync(&mut c, &cloud).await;
    assert_same(&mut [&mut a, &mut c], &cloud).await;
    assert_eq!(c.index().task(id_of(&c, "edit")).unwrap().details, "last");
}

/// A device that doesn't know when anything was changed comes back after a new
/// key. A change that others made while it was away counts, also one that is
/// older than what this device last saw, as it was sent late.
#[tokio::test]
async fn without_a_journal_after_a_new_key() {
    let cloud = Cloud::new(true);
    let (mut a, mut b, ..) = four_tasks(&cloud).await;
    let mut late = open().await;
    sync(&mut late, &cloud).await;
    let [edit, delete, complete] = ["edit", "delete", "complete"].map(|t| id_of(&a, t));
    at(&mut late, 100);
    late.update_task(edit, title("sent late")).await.unwrap();
    late.delete_task(delete).await.unwrap();
    at(&mut a, 200);
    for id in [edit, delete] {
        a.set_details(id, "seen by b").await;
    }
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    b.journal_new().clear();
    b.noted_to = None;
    at(&mut b, 300);
    b.update_task(complete, title("by b")).await.unwrap();
    sync(&mut late, &cloud).await;
    // As Taskwarrior does it.
    let purged = id_of(&a, "move").0;
    let mut purge = Operations::new();
    let data = a.load_data(purged).await.unwrap();
    data.unwrap().delete(&mut purge);
    a.commit_as_is(purge).await.unwrap();
    sync(&mut a, &cloud).await;
    new_key(&cloud, Uuid::from_u128(2)).await;
    sync(&mut b, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    assert_eq!(titles(&a), ["by b", "sent late"]);
    // Told which account it has, it still knows the one before.
    b.journal_new().clear();
    let (old, new) = (Uuid::nil(), Uuid::from_u128(2));
    assert_eq!(
        b.accounts(Some(new)).await.unwrap(),
        HashSet::from([old, new])
    );
    assert!(b.accounts(None).await.unwrap().is_empty());
}

/// A device that has guessed times brings a change back that the server lost.
/// They stay guesses there: a change made offline meanwhile, whose time is
/// known, counts as later. Also when the device was stopped before it sent them.
#[tokio::test]
async fn a_guess_gives_way() {
    for new_key in [true, false] {
        let cloud = Cloud::new(false);
        let (mut a, mut b, ..) = four_tasks(&cloud).await;
        let mut late = open().await;
        sync(&mut late, &cloud).await;
        let backup = cloud.backup();
        let edit = id_of(&a, "edit");
        at(&mut a, 100);
        a.update_task(edit, title("by a")).await.unwrap();
        at(&mut late, 150);
        late.update_task(edit, title("later")).await.unwrap();
        at(&mut a, 200);
        a.set_details(edit, "last").await;
        sync(&mut a, &cloud).await;
        sync(&mut b, &cloud).await;
        b.journal_new().clear();
        b.noted_to = None;
        cloud.restore(backup);
        if new_key {
            put_back(&mut b, Uuid::nil(), &cloud, Uuid::from_u128(2)).await;
        } else {
            cloud.dies_after(Some(0));
            let stopped = b.sync_own_with(&mut cloud.server(), false).await;
            assert!(stopped.is_err());
            cloud.dies_after(None);
            sync(&mut a, &cloud).await;
        }
        sync(&mut late, &cloud).await;
        sync(&mut b, &cloud).await;
        sync(&mut a, &cloud).await;
        assert_same(&mut [&mut a, &mut b, &mut late], &cloud).await;
        let task = a.index().task(edit).unwrap();
        assert_eq!(
            (&*task.title, &*task.details),
            ("later", "last"),
            "{new_key}"
        );
    }
}

/// Another device's upload arrives between the combining and the sending.
#[tokio::test]
async fn the_server_changes_meanwhile() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, backup) = t1_t2_t3(&cloud).await;
    b.add_task(task("from b", &ListKey::MyTasks)).await.unwrap();
    cloud.restore(backup.clone());
    let other = Cloud::new(false);
    other.restore(backup);
    sync(&mut b, &other).await;
    cloud.0.borrow_mut().meanwhile = Some(other.backup());
    sync(&mut a, &cloud).await;
    // Nothing to undo: it was worked out from other values.
    let before = records(&mut a).await;
    assert!(!a.undo().await.unwrap());
    assert_eq!(records(&mut a).await, before);
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    assert_eq!(titles(&a), ["T1", "T2", "T3", "from b"]);
}

/// Two changes at the very same time: one of them, and the same everywhere.
#[tokio::test]
async fn equal_times_agree() {
    for a_first in [true, false] {
        let cloud = Cloud::new(false);
        let (mut a, mut b, _, backup) = four_tasks(&cloud).await;
        let id = id_of(&a, "edit");
        let when = chrono::Utc::now() + chrono::Duration::seconds(50);
        for (s, name) in [(&mut a, "from a"), (&mut b, "from b")] {
            let mut ops = taskchampion::Operations::new();
            let mut data = s.load_data(id.0).await.unwrap().unwrap();
            data.update("description", Some(name.into()), &mut ops);
            if let Operation::Update { timestamp, .. } = &mut ops[0] {
                *timestamp = when;
            }
            s.replica.commit_operations(ops).await.unwrap();
        }
        sync(&mut a, &cloud).await;
        cloud.restore(backup);
        sync_in_turn(&mut a, &mut b, a_first, &cloud).await;
        assert_same(&mut [&mut a, &mut b], &cloud).await;
        assert!(titles(&a).iter().any(|t| t.starts_with("from ")));
    }
}

/// Versions that lead back to an earlier one end the read, not loop.
#[tokio::test]
async fn a_history_that_goes_round_is_refused() {
    let cloud = Cloud::new(false);
    let (mut a, ..) = t1_t2_t3(&cloud).await;
    let mut held = cloud.backup();
    let (first, last) = (held.versions[0].0, held.versions[1].0);
    held.versions
        .push((first, last, held.versions[0].2.clone()));
    cloud.restore(held);
    a.unsynced_and_base().await.unwrap();
    let e = crate::restore::fetch(&mut *cloud.server())
        .await
        .err()
        .unwrap();
    assert_eq!(e.kind(), "corrupt");
    let to = (Uuid::nil(), Uuid::from_u128(5));
    let e = crate::restore::fetch_earlier(&mut *cloud.server(), to, 9).await;
    assert_eq!(e.err().unwrap().kind(), "corrupt");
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

/// Stopped at each request of the sync that puts things back, or of the first
/// upload there is: the next one goes on. TaskChampion sends at most about 1 MB
/// in a version.
#[tokio::test]
async fn stopped_halfway_it_goes_on() {
    for (big, first) in [(false, false), (true, false), (true, true)] {
        for stop in 0..4 {
            let cloud = Cloud::new(true);
            let (mut a, mut b, _) = t1_t2_t3(&cloud).await;
            if first {
                (a, b) = (open().await, open().await);
            }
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
            assert_eq!(out.is_err(), stop == 0 || big, "{stop} {big}");
            // Velvet itself never goes on midway.
            let held = cloud.backup();
            assert!(held.versions.first().is_none_or(|v| v.1.is_nil()));
            let before = titles(&a);
            if stop > 0 && !big {
                assert_eq!(out.unwrap().put_back, 3);
            }
            cloud.dies_after(None);
            // Another device fills in what it has meanwhile. It has nothing to
            // send, and must notice all the same.
            let filled = sync(&mut b, &cloud).await.put_back;
            if !big {
                assert_eq!(filled, if stop == 0 { 2 } else { 0 });
            }
            sync(&mut a, &cloud).await;
            assert_same(&mut [&mut a, &mut b], &cloud).await;
            assert_eq!(titles(&a), before);
            let count = 3 * usize::from(!first) + 30 * usize::from(big);
            assert_eq!(titles(&a).len(), count);
        }
    }
}

/// A first upload stopped after a part of it; another device took that part and
/// removed a task of it outright, as Taskwarrior does. It doesn't come back.
#[tokio::test]
async fn a_task_purged_during_an_upload_stays_away() {
    for how in [How::Upload, How::Own] {
        for loses_answer in [true, false] {
            let cloud = Cloud::new(false);
            let (mut a, mut b) = (open().await, open().await);
            for n in 0..30 {
                let mut t = task(&format!("big {n}"), &ListKey::MyTasks);
                t.details = "x".repeat(100_000);
                a.add_task(t).await.unwrap();
            }
            cloud.dies_after(Some(1));
            cloud.0.borrow_mut().loses_answer = loses_answer;
            let server = &mut cloud.server();
            a.syncs_with(Some(Uuid::nil()));
            a.sync_how(server, false, how).await.unwrap_err();
            cloud.dies_after(None);
            sync(&mut b, &cloud).await;
            let gone = b.index().tasks.values().next().unwrap().id;
            let mut purge = Operations::new();
            let data = b.load_data(gone.0).await.unwrap();
            data.unwrap().delete(&mut purge);
            b.commit_as_is(purge).await.unwrap();
            sync(&mut b, &cloud).await;
            a.sync_how(server, false, how).await.unwrap();
            assert_same(&mut [&mut a, &mut b], &cloud).await;
            assert_eq!(titles(&a).len(), 29);
            assert!(!a.index().tasks.contains_key(&gone));
        }
    }
}

/// Stopped at each request, an upload changes nothing here, and the next one
/// goes on.
#[tokio::test]
async fn an_upload_stopped_at_any_request_goes_on() {
    for big in [false, true] {
        for stop in 0.. {
            let (old, new) = (Cloud::new(true), Cloud::new(true));
            new.0.borrow_mut().held.account = Uuid::from_u128(9);
            let (mut a, _, _) = t1_t2_t3(&old).await;
            for e in a.journal_new().iter_mut() {
                e.account = Some(Uuid::nil());
            }
            if big {
                for n in 0..30 {
                    let mut t = task(&format!("big {n}"), &ListKey::MyTasks);
                    t.details = "x".repeat(100_000);
                    a.add_task(t).await.unwrap();
                }
            }
            let (was, before) = (a.unsynced_and_base().await.unwrap(), records(&mut a).await);
            new.0.borrow_mut().unread_after = Some(stop);
            let done = upload_all(&mut a, &new).await.is_ok();
            new.0.borrow_mut().unread_after = None;
            if !done {
                let now = a.unsynced_and_base().await.unwrap();
                // Unless it went over already, as all is there.
                assert!(now == was || new.backup().versions.iter().any(|v| v.0 == now.1));
                assert_eq!(records(&mut a).await, before);
                // To the old account and back.
                a.syncs_with(Some(Uuid::nil()));
                sync(&mut a, &old).await;
                assert_same(&mut [&mut a], &old).await;
                a.add_task(task("since", &ListKey::MyTasks)).await.unwrap();
                upload_all(&mut a, &new).await.unwrap();
            }
            assert_same(&mut [&mut a], &new).await;
            let count = 3 + 30 * usize::from(big) + usize::from(!done);
            assert_eq!(titles(&a).len(), count);
            if done {
                assert!(stop > 4, "{stop}");
                break;
            }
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
            entry: Default::default(),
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

/// A device that started from a snapshot of `cloud`, over a connection, as the
/// engine has it; and how many versions it has to read.
async fn from_a_snapshot(cloud: &Cloud) -> (Mem, usize) {
    let (mut a, ..) = four_tasks(cloud).await;
    for n in 0..5 {
        a.set_details(id_of(&a, "edit"), &format!("{n}")).await;
        sync(&mut a, cloud).await;
    }
    cloud.0.borrow_mut().snapshots = true;
    a.set_details(id_of(&a, "edit"), "last").await;
    sync(&mut a, cloud).await;
    let versions = cloud.backup().versions.len();
    let cfg = SyncConfig {
        url: "http://127.0.0.1:1".into(),
        client_id: Uuid::nil(),
        secret: vec![],
        avoid_snapshots: false,
    };
    let mut c = open().await;
    let mut connection = Connection::over(&cfg, Box::new(cloud.clone()));
    let out = c.sync_own_with(connection.start_sync(), false).await;
    out.unwrap();
    c.connection = Some(connection);
    cloud.0.borrow_mut().requests = 0;
    (c, versions)
}

/// Also when it is read one by one, in between other work.
#[tokio::test]
async fn an_earlier_version_is_one_request() {
    let cloud = Cloud::new(false);
    let (mut c, versions) = from_a_snapshot(&cloud).await;
    let mut reads = 0;
    while c.can_read_earlier() {
        c.read_earlier(1).await;
        reads += 1;
        if reads == versions - 1 {
            // The next sync still asks the server what it has first.
            let mut last = c.connection.take().unwrap();
            let before = cloud.0.borrow().requests;
            assert_eq!(before, reads);
            c.sync_own_with(last.start_sync(), false).await.unwrap();
            assert_eq!(cloud.0.borrow().requests, before + 1);
            cloud.0.borrow_mut().requests = before;
            c.connection = Some(last);
        }
    }
    assert_eq!((reads, cloud.0.borrow().requests), (versions, versions));
    assert!(known(&mut c).await.1.is_whole());
}

/// The account was emptied before a device had read it all.
#[tokio::test]
async fn reading_an_emptied_account_ends() {
    let cloud = Cloud::new(false);
    let (mut c, _) = from_a_snapshot(&cloud).await;
    c.read_earlier(2).await;
    assert!(c.can_read_earlier());
    cloud.empty();
    cloud.0.borrow_mut().requests = 0;
    for _ in 0..50 {
        c.read_earlier(1).await;
    }
    assert!(!c.can_read_earlier());
    assert!(cloud.0.borrow().requests < 5);
    // The next sync puts it all back.
    sync(&mut c, &cloud).await;
    assert_same(&mut [&mut c], &cloud).await;
    assert_eq!(c.index().task(id_of(&c, "edit")).unwrap().details, "last");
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

/// Another device's change arrives after a big one was combined, as its first
/// part goes out: the later parts are compared with it too.
#[tokio::test]
async fn the_server_changes_before_a_big_change_is_sent() {
    let cloud = Cloud::new(false);
    let (mut a, mut b, _, synced) = four_tasks(&cloud).await;
    let edit = id_of(&a, "edit");
    at(&mut a, 50);
    for n in 0..20 {
        let mut t = task(&format!("big {n}"), &ListKey::MyTasks);
        t.details = "x".repeat(100_000);
        a.add_task(t).await.unwrap();
    }
    // In the second part, and older than the other device's.
    a.update_task(edit, title("a, older")).await.unwrap();
    at(&mut b, 100);
    b.update_task(edit, title("b, later")).await.unwrap();
    let other = Cloud::new(false);
    other.restore(synced);
    sync(&mut b, &other).await;
    cloud.0.borrow_mut().meanwhile = Some(other.backup());
    sync(&mut a, &cloud).await;
    assert_same(&mut [&mut a, &mut b], &cloud).await;
    assert_eq!(a.index().task(edit).unwrap().title, "b, later");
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
    fn id(&mut self) -> Uuid {
        self.roll(2);
        Uuid::from_u64_pair(1, self.0)
    }
}

/// The last change made to each property anywhere, by the clock.
type Ledger = HashMap<(Uuid, String), (chrono::DateTime<chrono::Utc>, Option<String>)>;

/// Adds what `s` changed and hasn't sent.
async fn note(s: &mut Mem, ledger: &mut Ledger) {
    for op in s.unsynced_operations().await.unwrap() {
        if let Operation::Update {
            uuid,
            property,
            value,
            timestamp,
            ..
        } = op
            && property != MODIFIED
        {
            let last = ledger.entry((uuid, property)).or_default();
            if timestamp >= last.0 {
                *last = (timestamp, value);
            }
        }
    }
}

/// Changes that were seen when another one was made in their place.
type Replaced = HashSet<(Uuid, String, Option<String>, i64)>;

/// Adds those that `s` replaced and hasn't sent.
async fn note_replaced(s: &mut Mem, replaced: &mut Replaced) {
    let mut set = HashMap::new();
    let (unsynced, journal) = known(s).await;
    for op in unsynced {
        if let Operation::Update {
            uuid,
            property,
            old_value,
            value,
            timestamp,
        } = op
        {
            // Changed back: it may have the time of the first one.
            replaced.retain(|(u, p, v, _)| (u, p, v) != (&uuid, &property, &value));
            let key = (uuid, property);
            let before = set.insert(key.clone(), timestamp);
            if let Some(at) = before.or_else(|| journal.changed(key.0, &key.1)) {
                let at = at.timestamp_nanos_opt().unwrap();
                replaced.insert((key.0, key.1, old_value, at));
            }
        }
    }
}

async fn known(s: &mut Mem) -> (Vec<Operation>, super::journal::Journal) {
    let (unsynced, base) = s.unsynced_and_base().await.unwrap();
    let entries = s.journal_entries().await;
    (unsynced, super::journal::Journal::new(&entries, base))
}

type Drops = HashSet<(Uuid, String)>;

/// The properties whose change on this device its next sync drops, with its
/// time: TaskChampion does so when another device's change to the same value
/// arrives by an ordinary sync (its next release doesn't).
async fn note_drops(s: &mut Mem, cloud: &Cloud, drops: &mut Drops) {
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
            let of = |key: &str| op["Update"][key].as_str().map(String::from);
            arrive.insert((of("uuid"), of("property"), of("value")));
        }
    }
    for op in unsynced {
        if let Operation::Update {
            uuid,
            property,
            value,
            ..
        } = op
            && arrive.contains(&(Some(uuid.to_string()), Some(property.clone()), value))
        {
            drops.insert((uuid, property));
        }
    }
}

/// One change of any kind to a task from the dice.
async fn change(s: &mut Mem, dice: &mut Dice, step: usize, work: &ListKey) {
    let mut ids: Vec<TaskId> = s.index().tasks.keys().copied().collect();
    ids.sort_by_key(|id| id.0);
    let some = |dice: &mut Dice| (!ids.is_empty()).then(|| ids[dice.roll(ids.len())]);
    let list = [ListKey::MyTasks, work.clone()][dice.roll(2)].clone();
    let what = dice.roll(12);
    if what < 4 {
        let mut new = task(&format!("new at {step}"), &list);
        match what {
            // A subtask, if there is a task that can have one.
            2 => new.parent = some(dice),
            3 => {
                new.when = Some(crate::model::When::AllDay(crate::test_support::today()));
                new.repeat = Some(RepeatRule {
                    freq: Freq::Daily,
                    interval: 1,
                    weekdays: vec![],
                    monthly: None,
                    end: RepeatEnd::Never,
                });
            }
            _ => {}
        }
        // From the dice too, so that a seed repeats a run exactly.
        let id = TaskId(Uuid::from_u64_pair(dice.0, step as u64));
        let _ = s.add_task_as(id, new).await;
        return;
    }
    let Some(id) = some(dice) else { return };
    // Some are refused, such as a change to a deleted task.
    let _ = match what {
        4..7 => {
            s.update_task(id, title(&format!("changed at {step}")))
                .await
        }
        7 => s.complete(id).await.map(|_| ()),
        8 => s.uncomplete(id).await,
        9 => s.delete_task(id).await,
        _ => {
            // To the other list, to the top, after another one, or under one.
            let after = some(dice).filter(|_| dice.roll(2) == 0);
            let parent = some(dice).filter(|_| dice.roll(4) == 0);
            let to = MoveTo {
                list,
                parent,
                after,
            };
            s.move_task(id, to).await
        }
    };
}

/// `s`, which had the account under `has`, syncs, or signs in again after its
/// key was replaced or a restored server took that back. With `doubts` it is
/// stopped before it has read all it lacks, or loses its journal.
async fn comes_back(s: &mut Mem, has: &mut Uuid, cloud: &Cloud, dice: &mut Dice, doubts: bool) {
    let now = cloud.backup().account;
    if !is_own(s, *has, cloud).await {
        // Emptied, and not known to be the same: that takes another device.
        assert!(cloud.backup().versions.is_empty());
        return;
    }
    let earlier = *has != now && s.accounts(Some(*has)).await.unwrap().contains(&now);
    // Otherwise with the earlier key.
    let puts_back = earlier && dice.roll(4) != 0;
    if puts_back {
        put_back(s, *has, cloud, dice.id()).await;
    }
    let now = cloud.backup().account;
    s.syncs_with(Some(now));
    if !doubts || puts_back || dice.roll(3) == 0 {
        sync(s, cloud).await;
        *has = now;
        return;
    }
    if dice.roll(3) == 0 {
        s.journal_new().clear();
        s.noted_to = None;
        s.syncs_with(Some(now));
    }
    cloud.0.borrow_mut().unread_after = Some(dice.roll(12));
    if s.sync_own_with(&mut cloud.server(), false).await.is_ok() {
        *has = now;
        while s.gap.is_some() {
            let read = s.read_earlier_from(&mut cloud.server(), 3).await;
            if read.is_err() {
                break;
            }
        }
    }
    cloud.0.borrow_mut().unread_after = None;
}

/// An upload that stops anywhere before its end, which changes nothing here.
async fn upload_that_fails(s: &mut Mem, cloud: &Cloud, luck: &mut Dice) {
    let before = (s.unsynced_and_base().await.unwrap(), records(s).await);
    if luck.roll(2) == 0 {
        cloud.dies_after(Some(0));
        cloud.0.borrow_mut().loses_answer = luck.roll(2) == 0;
    }
    // Two more reads than versions, and it has everything.
    let reads = luck.roll(cloud.backup().versions.len() + 3);
    cloud.0.borrow_mut().unread_after = Some(reads);
    let out = upload_all(s, cloud).await;
    cloud.dies_after(None);
    cloud.0.borrow_mut().unread_after = None;
    assert!(out.is_err());
    let now = (s.unsynced_and_base().await.unwrap(), records(s).await);
    assert_eq!(now, before);
}

/// What happens in a run at random.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Run {
    /// The server loses what it had; everybody knows when they changed what.
    Disasters,
    /// Some don't know that, as requests fail and journals get lost. The server
    /// loses nothing.
    Doubts,
    /// Both, and the clocks differ. An older change may win then, but no task is
    /// lost.
    Both,
    /// Only the key is replaced, and the devices' clocks differ. The times say
    /// nothing then, but no change comes back that somebody replaced knowingly.
    Clocks,
}

async fn one_run(seed: u64, snapshots: bool, run: Run) {
    let doubts = matches!(run, Run::Doubts | Run::Both);
    let disaster = matches!(run, Run::Disasters | Run::Both);
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let cloud = Cloud::new(snapshots);
    // How far each device's clock is off.
    let off = [0; 5].map(|_| match run {
        Run::Clocks | Run::Both => dice.roll(400) as i64 - 200,
        _ => 0,
    });
    let mut ledger = Ledger::default();
    let mut replaced = Replaced::new();
    let mut drops = Drops::new();
    // The settings are there from the start, with the account's ids after it
    // got a new key.
    let first = Store::open(InMemoryStorage::new(), chrono_tz::UTC).await;
    let mut devices = vec![first.unwrap(), open().await, open().await];
    // Another account, which some begin to fill now and then.
    let elsewhere = Cloud::new(snapshots);
    elsewhere.0.borrow_mut().held.account = Uuid::from_u128(9);
    let mut luck = Dice(dice.0 ^ 0xFF);
    cloud.0.borrow_mut().held.account = Uuid::from_u128(1);
    // Each one's last account.
    let mut has = vec![Uuid::from_u128(1); 3];
    let work = devices[0].create_list("Work").await.unwrap();
    note(&mut devices[0], &mut ledger).await;
    for (s, has) in devices.iter_mut().zip(&mut has) {
        comes_back(s, has, &cloud, &mut dice, false).await;
    }
    let mut backup = cloud.backup();
    let (mut disasters, mut keys) = (0, 0);
    for step in 1..=70 {
        if devices.len() < 5 && dice.roll(30) == 0 {
            let mut n = open().await;
            at(&mut n, step as i64 * 10 + off[devices.len()]);
            let mut on = Uuid::nil();
            comes_back(&mut n, &mut on, &cloud, &mut dice, doubts).await;
            note(&mut n, &mut ledger).await;
            // An emptied account has no list until somebody comes back.
            if n.index().lists.len() == 1 {
                devices.push(n);
                has.push(on);
            }
        }
        let n = dice.roll(devices.len());
        let s = &mut devices[n];
        at(s, step as i64 * 10 + off[n]);
        if luck.roll(8) == 0 {
            upload_that_fails(s, &elsewhere, &mut luck).await;
        }
        match dice.roll(16) {
            0..10 => {
                change(s, &mut dice, step, &work).await;
                note(s, &mut ledger).await;
                if run == Run::Clocks {
                    note_replaced(s, &mut replaced).await;
                }
            }
            10..13 => {
                note_drops(s, &cloud, &mut drops).await;
                comes_back(s, &mut has[n], &cloud, &mut dice, doubts).await;
                // It may end a series of repeats.
                note(s, &mut ledger).await;
            }
            13 if !is_own(s, has[n], &cloud).await => {}
            13 => {
                let now = cloud.backup().account;
                s.syncs_with(Some(now));
                // Stopped, before the server got it or before the answer.
                note_drops(s, &cloud, &mut drops).await;
                cloud.dies_after(Some(0));
                cloud.0.borrow_mut().loses_answer = dice.roll(2) == 0;
                if s.sync_own_with(&mut cloud.server(), false).await.is_ok() {
                    has[n] = now;
                }
                cloud.dies_after(None);
                cloud.0.borrow_mut().loses_answer = false;
                note(s, &mut ledger).await;
            }
            14 if dice.roll(2) == 0 => backup = cloud.backup(),
            15 if disaster && step > 15 && disasters < 3 && dice.roll(3) == 0 => {
                disasters += 1;
                match dice.roll(2) {
                    0 => cloud.empty(),
                    _ => cloud.restore(backup.clone()),
                }
            }
            15 if keys < 4 && dice.roll(2) == 0 && is_own(s, has[n], &cloud).await => {
                keys += 1;
                note_drops(s, &cloud, &mut drops).await;
                // Without that it isn't replaced.
                comes_back(s, &mut has[n], &cloud, &mut dice, false).await;
                note(s, &mut ledger).await;
                new_key(&cloud, dice.id()).await;
                comes_back(s, &mut has[n], &cloud, &mut dice, false).await;
            }
            _ => {}
        }
    }
    // One more, so that every run has one, and everybody comes back.
    match dice.roll(2) {
        _ if !disaster => new_key(&cloud, dice.id()).await,
        0 => cloud.empty(),
        _ => cloud.restore(backup),
    }
    // Until nobody has anything to send or to get, which mustn't take long: a
    // device may end a series of repeats and send that the next time.
    let mut settled = false;
    for round in 0..8 {
        let mut order: Vec<usize> = (0..devices.len()).collect();
        while !order.is_empty() {
            let n = order.swap_remove(dice.roll(order.len()));
            // Later than all that it may get: a sync can end a series of repeats.
            at(&mut devices[n], 800 + off[n]);
            note_drops(&mut devices[n], &cloud, &mut drops).await;
            let doubts = doubts && round == 0;
            comes_back(&mut devices[n], &mut has[n], &cloud, &mut dice, doubts).await;
            note(&mut devices[n], &mut ledger).await;
        }
        let latest = cloud.backup().versions.last().map(|v| v.0);
        settled = true;
        for s in &mut devices {
            let (unsynced, base) = s.unsynced_and_base().await.unwrap();
            settled &= unsynced.is_empty() && Some(base) == latest;
        }
        if settled {
            break;
        }
    }
    assert!(settled, "seed {seed}, {run:?}: they go on and on");
    let mut fresh = open().await;
    sync(&mut fresh, &cloud).await;
    let want = records(&mut fresh).await;
    for (n, s) in devices.iter_mut().enumerate() {
        assert_eq!(
            records(s).await,
            want,
            "seed {seed}, {run:?}: device {n} differs"
        );
    }
    // The one that began it goes on, and nobody else.
    let to = elsewhere.backup();
    for s in &mut devices {
        let id = s.upload_to(to.account).await.unwrap();
        let server = &mut elsewhere.server();
        let begun = crate::restore::begun_by(server.as_mut(), id).await;
        if begun.unwrap() != crate::restore::Begun::Elsewhere {
            upload_all(s, &elsewhere).await.unwrap();
            let mut fresh = open().await;
            sync(&mut fresh, &elsewhere).await;
            assert_eq!(records(&mut fresh).await, want, "seed {seed}, {run:?}");
            break;
        }
        assert!(upload_all(s, &elsewhere).await.is_err());
        assert_eq!(records(s).await, want, "seed {seed}, {run:?}");
    }
    let (_, journal) = known(&mut fresh).await;
    for (uuid, property, value, at) in replaced {
        let now = want.get(&uuid).and_then(|r| r.get(&property));
        let set = journal.changed(uuid, &property);
        let is_back =
            now == value.as_ref() && set.is_some_and(|t| t.timestamp_nanos_opt() == Some(at));
        assert!(
            !is_back || property == MODIFIED || drops.contains(&(uuid, property.clone())),
            "seed {seed}, snapshots {snapshots}: {property} of {uuid} is {now:?} again"
        );
    }
    for ((uuid, property), (_, last)) in &ledger {
        let Some(got) = want.get(uuid) else {
            panic!("seed {seed}, snapshots {snapshots}, {run:?}: {uuid} is lost");
        };
        if matches!(run, Run::Both | Run::Clocks) {
            continue;
        }
        let got = got.get(property);
        if got != last.as_ref() && !drops.contains(&(*uuid, property.clone())) {
            panic!(
                "seed {seed}, snapshots {snapshots}, {run:?}: {property} of {uuid}: {got:?}, not {last:?}"
            );
        }
    }
}

/// Says how to repeat a seed that failed, also when an `unwrap` did.
struct NamedOnPanic(u64);

impl Drop for NamedOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "to repeat: VELVET_RESTORE_FROM={} VELVET_RESTORE_SEEDS=1 \
                 cargo test --release -p velvet-core --lib nothing_is_lost_at_random",
                self.0
            );
        }
    }
}

/// Devices edit, sync, stop halfway, replace the key and come back in any order,
/// to a server that lost some or all it had: they end up the same, with every
/// task, and with the last change made to each property. So a deleted task stays
/// deleted too. [`Run`] has what each kind can't keep.
#[tokio::test]
async fn nothing_is_lost_at_random() {
    let from = |name: &str, or: u64| std::env::var(name).map_or(or, |s| s.parse().unwrap());
    let first = from("VELVET_RESTORE_FROM", 1);
    // Few here; CI's pushes to main try 300 new ones each.
    for seed in first..first + from("VELVET_RESTORE_SEEDS", 10) {
        let _named = NamedOnPanic(seed);
        for run in [Run::Disasters, Run::Doubts, Run::Both, Run::Clocks] {
            one_run(seed, false, run).await;
            one_run(seed, true, run).await;
        }
    }
}
