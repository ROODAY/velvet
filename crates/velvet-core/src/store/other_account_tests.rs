//! A device that goes over to another account, which has tasks: it takes what
//! the account has, or is merged into it.

use super::restore_tests::{Cloud, Held, id_of, records, task, title, titles};
use crate::keys::{KIND, KIND_LIST, META_UUID, STATUS};
use crate::model::ListKey;
use crate::store::{How, Store};
use crate::sync::SyncOutcome;
use std::collections::BTreeMap;
use taskchampion::Operation;
use taskchampion::storage::Storage;
use taskchampion::storage::inmemory::InMemoryStorage;
use uuid::Uuid;

const TZ: chrono_tz::Tz = chrono_tz::UTC;

/// Where a device keeps its data.
trait Disk {
    type S: Storage;
    /// Whether it is still there when it is opened again.
    const STAYS: bool;
    fn new() -> Self;
    async fn open(&self) -> Self::S;
}

struct Memory;

impl Disk for Memory {
    type S = InMemoryStorage;
    const STAYS: bool = false;
    fn new() -> Self {
        Memory
    }
    async fn open(&self) -> InMemoryStorage {
        InMemoryStorage::new()
    }
}

#[cfg(feature = "native")]
struct Sqlite(tempfile::TempDir);

#[cfg(feature = "native")]
impl Disk for Sqlite {
    type S = taskchampion::SqliteStorage;
    const STAYS: bool = true;
    fn new() -> Self {
        Sqlite(tempfile::tempdir().unwrap())
    }
    async fn open(&self) -> Self::S {
        let mode = taskchampion::storage::AccessMode::ReadWrite;
        let open = taskchampion::SqliteStorage::new(self.0.path(), mode, true);
        open.await.unwrap()
    }
}

#[cfg(target_arch = "wasm32")]
struct Idb(String);

#[cfg(target_arch = "wasm32")]
impl Disk for Idb {
    type S = taskchampion::IndexedDbStorage;
    const STAYS: bool = true;
    fn new() -> Self {
        Idb(format!("velvet-other-{}", Uuid::new_v4()))
    }
    async fn open(&self) -> Self::S {
        let open = taskchampion::IndexedDbStorage::new(self.0.clone());
        open.await.unwrap()
    }
}

/// Runs a test on every storage there is here.
macro_rules! on_every_disk {
    ($($name:ident: $test:ident,)*) => {$(
        #[cfg(feature = "native")]
        #[tokio::test]
        async fn $name() {
            $test::<Memory>().await;
            $test::<Sqlite>().await;
        }
        #[cfg(target_arch = "wasm32")]
        #[wasm_bindgen_test::wasm_bindgen_test]
        async fn $name() {
            $test::<Memory>().await;
            $test::<Idb>().await;
        }
    )*};
}

on_every_disk! {
    use_the_servers_tasks_is_all_or_nothing: takes_all_or_nothing,
    a_merge_stopped_at_any_request_changes_nothing: merge_stops_anywhere,
}

const X: Uuid = Uuid::from_u128(1);
const Y: Uuid = Uuid::from_u128(2);

fn cloud(account: Uuid) -> Cloud {
    let c = Cloud::new(true);
    c.0.borrow_mut().held.account = account;
    c
}

async fn with<S: Storage>(s: &mut Store<S>, c: &Cloud, how: How) -> crate::Result<SyncOutcome> {
    s.syncs_with(Some(c.backup().account));
    s.sync_how(&mut c.server(), false, how).await
}

async fn sync<S: Storage>(s: &mut Store<S>, c: &Cloud) {
    with(s, c, How::Own).await.unwrap();
}

async fn add<S: Storage>(s: &mut Store<S>, title: &str) {
    s.add_task(task(title, &ListKey::MyTasks)).await.unwrap();
}

async fn retitle<S: Storage>(s: &mut Store<S>, from: &str, to: &str) {
    s.update_task(id_of(s, from), title(to)).await.unwrap();
}

async fn on_memory() -> Store<InMemoryStorage> {
    Store::open(InMemoryStorage::new(), TZ).await.unwrap()
}

/// The account Y: a snapshot, and two versions after it.
async fn account_y() -> (Cloud, Store<InMemoryStorage>) {
    let y = cloud(Y);
    let mut s = on_memory().await;
    s.rename_list(&ListKey::MyTasks, "Inbox").await.unwrap();
    s.create_list("work").await.unwrap();
    sync(&mut s, &y).await;
    for t in ["theirs", "theirs too"] {
        add(&mut s, t).await;
        sync(&mut s, &y).await;
    }
    (y, s)
}

/// A device of the account X, with changes that aren't sent.
async fn device_of_x<S: Storage>(storage: S) -> (Cloud, Store<S>) {
    let x = cloud(X);
    let mut s = Store::open(storage, TZ).await.unwrap();
    for list in ["Home", "Work"] {
        s.create_list(list).await.unwrap();
    }
    for t in ["one", "two", "trash"] {
        add(&mut s, t).await;
    }
    sync(&mut s, &x).await;
    s.rename_list(&ListKey::MyTasks, "Mine").await.unwrap();
    retitle(&mut s, "two", "two, later").await;
    s.delete_task(id_of(&s, "trash")).await.unwrap();
    for n in 0..5 {
        add(&mut s, &format!("offline {n}")).await;
    }
    (x, s)
}

/// Everything a device keeps.
type State = (
    BTreeMap<Uuid, BTreeMap<String, String>>,
    (Vec<Operation>, Uuid),
);

async fn state<S: Storage>(s: &mut Store<S>) -> State {
    (records(s).await, s.unsynced_and_base().await.unwrap())
}

async fn reopened<D: Disk>(s: Store<D::S>, disk: &D) -> Store<D::S> {
    if !D::STAYS {
        return s;
    }
    drop(s);
    Store::open(disk.open().await, TZ).await.unwrap()
}

/// What a new device gets, and that `s` has the same.
async fn assert_is_the_accounts<S: Storage>(s: &mut Store<S>, y: &Cloud) {
    let mut fresh = Store::open_bare(InMemoryStorage::new(), TZ).await.unwrap();
    sync(&mut fresh, y).await;
    assert_eq!(records(s).await, records(&mut fresh).await);
}

async fn takes_all_or_nothing<D: Disk>() {
    let (y, mut theirs) = account_y().await;
    let there = y.backup().versions.len();
    let disk = D::new();
    let (_, mut s) = device_of_x(disk.open().await).await;
    let before = state(&mut s).await;
    // At the first version after the snapshot, and at the second.
    for stop in 0..2 {
        y.0.borrow_mut().unread_after = Some(stop);
        with(&mut s, &y, How::Take).await.unwrap_err();
        y.0.borrow_mut().unread_after = None;
        assert_eq!(state(&mut s).await, before, "{stop}");
        s = reopened(s, &disk).await;
        assert_eq!(state(&mut s).await, before, "{stop}");
    }
    // The account has nothing any more: neither has this device then.
    let held = y.backup();
    y.empty();
    with(&mut s, &y, How::Take).await.unwrap_err();
    assert_eq!(state(&mut s).await, before);
    y.restore(held);

    assert!(with(&mut s, &y, How::Take).await.unwrap().changed);
    assert_eq!(y.backup().versions.len(), there, "nothing was sent");
    for _ in 0..2 {
        assert!(s.unsynced_operations().await.unwrap().is_empty());
        assert!(!s.undo().await.unwrap());
        assert_is_the_accounts(&mut s, &y).await;
        s = reopened(s, &disk).await;
    }
    add(&mut s, "from here on").await;
    sync(&mut s, &y).await;
    sync(&mut theirs, &y).await;
    assert_eq!(titles(&theirs), titles(&s));
}

/// How a merge is stopped after so many requests.
#[derive(Debug, Clone, Copy)]
enum Stop {
    Read,
    Send,
    LoseAnswer,
}

fn stop_after(y: &Cloud, stop: Option<(Stop, usize)>) {
    let mut y = y.0.borrow_mut();
    y.unread_after = None;
    y.dies_after = None;
    y.loses_answer = false;
    match stop {
        Some((Stop::Read, n)) => y.unread_after = Some(n),
        Some((Stop::Send, n)) => y.dies_after = Some(n),
        Some((Stop::LoseAnswer, n)) => (y.dies_after, y.loses_answer) = (Some(n), true),
        None => {}
    }
}

async fn merge_stops_anywhere<D: Disk>() {
    for how in [Stop::Read, Stop::Send, Stop::LoseAnswer] {
        for n in 0.. {
            let why = format!("{how:?} {n}");
            let (y, mut theirs) = account_y().await;
            let disk = D::new();
            let (x, mut s) = device_of_x(disk.open().await).await;
            let before = state(&mut s).await;
            stop_after(&y, Some((how, n)));
            let done = with(&mut s, &y, How::Merge).await.is_ok();
            stop_after(&y, None);
            let mut want = vec!["one", "two, later", "theirs", "theirs too"];
            let offline: Vec<String> = (0..5).map(|n| format!("offline {n}")).collect();
            want.extend(offline.iter().map(String::as_str));
            if !done {
                assert_eq!(state(&mut s).await, before, "{why}");
                s = reopened(s, &disk).await;
                assert_eq!(state(&mut s).await, before, "{why}");
                // It is still a device of its old account.
                let mut other = on_memory().await;
                sync(&mut other, &x).await;
                retitle(&mut other, "one", "one, elsewhere").await;
                sync(&mut other, &x).await;
                sync(&mut s, &x).await;
                sync(&mut other, &x).await;
                assert_eq!(records(&mut other).await, records(&mut s).await, "{why}");
                want[0] = "one, elsewhere";
                // And the new one goes on meanwhile.
                retitle(&mut theirs, "theirs", "theirs, later").await;
                sync(&mut theirs, &y).await;
                want[2] = "theirs, later";
                with(&mut s, &y, How::Merge).await.unwrap();
            }
            want.sort();
            assert_eq!(titles(&s), want, "{why}");
            assert_is_the_accounts(&mut s, &y).await;
            assert!(s.unsynced_operations().await.unwrap().is_empty());
            assert!(!s.undo().await.unwrap());
            sync(&mut theirs, &y).await;
            assert_eq!(records(&mut theirs).await, records(&mut s).await, "{why}");
            let lists: Vec<String> = s.index().lists.values().map(|l| l.name.clone()).collect();
            assert_eq!(lists.iter().filter(|l| *l == "Home").count(), 1, "{why}");
            assert_eq!(lists.len(), 2, "{why}: {lists:?}");
            let name = s.index().meta.my_tasks_name.clone();
            assert_eq!(name.as_deref(), Some("Inbox"), "{why}");
            let trash = s.index().tasks.values().any(|t| t.title == "trash");
            assert!(!trash, "{why}");
            if done {
                assert!(n > 0, "{why}");
                break;
            }
        }
    }
}

/// More than one version, stopped after any of them: what arrived is in the
/// account, a device there may go on with it, and the rest follows.
#[tokio::test]
async fn a_big_merge_goes_on() {
    for lost in [Stop::Send, Stop::LoseAnswer] {
        for n in 0..4 {
            let why = format!("{lost:?} {n}");
            let (y, mut theirs) = account_y().await;
            let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
            for n in 0..30 {
                let mut t = task(&format!("big {n}"), &ListKey::Named("Home".into()));
                t.details = "x".repeat(100_000);
                s.add_task(t).await.unwrap();
            }
            let count = titles(&s).len();
            let before = state(&mut s).await;
            stop_after(&y, Some((lost, n)));
            with(&mut s, &y, How::Merge).await.unwrap_err();
            stop_after(&y, None);
            assert_eq!(state(&mut s).await, before, "{why}");

            sync(&mut theirs, &y).await;
            let mut arrived = titles(&theirs);
            arrived.retain(|t| t.starts_with("big"));
            let changed = arrived.len();
            if let [first, second, ..] = &arrived[..] {
                retitle(&mut theirs, first, "changed there").await;
                let id = id_of(&theirs, second);
                theirs.delete_task(id).await.unwrap();
                sync(&mut theirs, &y).await;
            }
            // Changed here since, whether it arrived or not.
            retitle(&mut s, "one", "one, later").await;
            with(&mut s, &y, How::Merge).await.unwrap();
            sync(&mut theirs, &y).await;
            assert_eq!(records(&mut theirs).await, records(&mut s).await, "{why}");
            let now = titles(&s);
            assert_eq!(now.len(), count + 2 - usize::from(changed > 1), "{why}");
            assert_eq!(now.contains(&"changed there".to_string()), changed > 1);
            assert!(now.contains(&"one, later".to_string()), "{why}");
            let home = s.index().lists.values().filter(|l| l.name == "Home");
            assert_eq!(home.count(), 1, "{why}: the list has its record");
        }
    }
}

/// Another device writes to the account just before this one does, or empties it.
#[tokio::test]
async fn an_account_that_changes_during_a_merge() {
    let (y, mut theirs) = account_y().await;
    let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
    let old = y.backup();
    add(&mut theirs, "just now").await;
    sync(&mut theirs, &y).await;
    let new = y.backup();
    y.restore(old);
    y.0.borrow_mut().meanwhile = Some(new);
    with(&mut s, &y, How::Merge).await.unwrap();
    assert!(titles(&s).contains(&"just now".to_string()));
    assert_is_the_accounts(&mut s, &y).await;

    let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
    let before = state(&mut s).await;
    y.0.borrow_mut().meanwhile = Some(Held {
        account: Y,
        ..Default::default()
    });
    with(&mut s, &y, How::Merge).await.unwrap_err();
    assert_eq!(state(&mut s).await, before);
    // An empty one then gets it all.
    with(&mut s, &y, How::Merge).await.unwrap();
    assert_is_the_accounts(&mut s, &y).await;
    assert_eq!(titles(&s).len(), 7);
}

/// A task both sides have: the later change counts, whichever side made it, and
/// a deletion is a change. What the account removed outright is new to it again,
/// unless it was this very copy.
#[tokio::test]
async fn a_task_that_both_have() {
    let (y, mut theirs) = account_y().await;
    let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
    // All of it is in Y, by an answer that got lost.
    stop_after(&y, Some((Stop::LoseAnswer, 0)));
    with(&mut s, &y, How::Merge).await.unwrap_err();
    stop_after(&y, None);
    sync(&mut theirs, &y).await;
    retitle(&mut s, "one", "older").await;
    retitle(&mut theirs, "one", "newer").await;
    retitle(&mut theirs, "two, later", "older").await;
    retitle(&mut s, "two, later", "newest").await;
    let id = id_of(&theirs, "offline 0");
    theirs.delete_task(id).await.unwrap();
    s.delete_task(id_of(&s, "offline 1")).await.unwrap();
    let purged = id_of(&theirs, "offline 2");
    let mut ops = taskchampion::Operations::new();
    let mut data = theirs.load_data(purged.0).await.unwrap().unwrap();
    data.delete(&mut ops);
    theirs.commit_as_is(ops).await.unwrap();
    sync(&mut theirs, &y).await;
    with(&mut s, &y, How::Merge).await.unwrap();
    sync(&mut theirs, &y).await;
    assert_eq!(records(&mut theirs).await, records(&mut s).await);
    let want = [
        "newer",
        "newest",
        "offline 3",
        "offline 4",
        "theirs",
        "theirs too",
    ];
    assert_eq!(titles(&s), want);

    // Another copy of the purged task isn't the one that was removed.
    let mut again = on_memory().await;
    let props = [("description", "offline 2"), (STATUS, "pending")];
    let props = props.map(|(k, v)| (k.to_string(), v.to_string()));
    let rec = (purged.0, props.into_iter().collect());
    again.import_as_new(vec![rec]).await.unwrap();
    with(&mut again, &y, How::Merge).await.unwrap();
    assert!(again.index().tasks.contains_key(&purged));
}

/// An account that Taskwarrior filled has no settings: this device's go there.
#[tokio::test]
async fn an_account_without_settings_gets_these() {
    let y = cloud(Y);
    let mut tw = Store::open_bare(InMemoryStorage::new(), TZ).await.unwrap();
    let props = [("description", "from tw"), (STATUS, "pending")];
    let props = props.map(|(k, v)| (k.to_string(), v.to_string()));
    let rec = (Uuid::from_u128(7), props.into_iter().collect());
    tw.import_as_new(vec![rec]).await.unwrap();
    sync(&mut tw, &y).await;
    let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
    with(&mut s, &y, How::Merge).await.unwrap();
    sync(&mut tw, &y).await;
    assert_eq!(tw.index().meta.my_tasks_name.as_deref(), Some("Mine"));

    // One that takes such an account has settings all the same.
    let y = cloud(Y);
    let mut tw = Store::open_bare(InMemoryStorage::new(), TZ).await.unwrap();
    add(&mut tw, "from tw").await;
    sync(&mut tw, &y).await;
    let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
    with(&mut s, &y, How::Take).await.unwrap();
    assert_eq!(s.index().meta.schema, crate::keys::SCHEMA_VERSION);
    assert_eq!(s.index().meta.my_tasks_name, None);
    assert_eq!(titles(&s), ["from tw"]);
}

/// Another process (`velvet add`) adds a task while this one merges: before what
/// is here is read again to go over, and after.
#[cfg(feature = "native")]
#[tokio::test]
async fn a_task_added_during_a_merge_goes_along() {
    let (y, _) = account_y().await;
    let disk = Sqlite::new();
    let (_, mut s) = device_of_x(disk.open().await).await;
    let mut second = Store::open(disk.open().await, TZ).await.unwrap();
    // Read, then changed by the other one: nothing is committed.
    let device = s.device().await.unwrap();
    let (here, base) = (device.records.clone(), device.base);
    add(&mut second, "from the second").await;
    let before = state(&mut second).await;
    let with_ = super::tap::Combine {
        base,
        unsynced: device.unsynced,
        entry: Default::default(),
        give: vec![],
    };
    assert!(!s.go_over(here, Default::default(), with_).await.unwrap());
    assert_eq!(state(&mut s).await, before);
    with(&mut s, &y, How::Merge).await.unwrap();
    assert!(titles(&s).contains(&"from the second".to_string()));
    assert_is_the_accounts(&mut s, &y).await;
    // The other one is on the new account with it.
    add(&mut second, "and another").await;
    sync(&mut second, &y).await;
    assert_is_the_accounts(&mut second, &y).await;
}

/// The lists of the device come after the account's, and one that the account
/// has only by its tasks isn't made again.
#[tokio::test]
async fn lists_of_a_merge() {
    let (y, mut theirs) = account_y().await;
    let errands = theirs.create_list("Errands").await.unwrap();
    theirs.add_task(task("bread", &errands)).await.unwrap();
    let lists = theirs.index().lists.values();
    let id = lists.filter(|l| l.name == "Errands").map(|l| l.uuid).next();
    let mut ops = taskchampion::Operations::new();
    let mut data = theirs.load_data(id.unwrap()).await.unwrap().unwrap();
    data.delete(&mut ops);
    theirs.commit_as_is(ops).await.unwrap();
    sync(&mut theirs, &y).await;
    let (_, mut s) = device_of_x(InMemoryStorage::new()).await;
    s.create_list("errands").await.unwrap();
    with(&mut s, &y, How::Merge).await.unwrap();
    let all = records(&mut s).await;
    let lists = all
        .values()
        .filter(|r| r.get(KIND).is_some_and(|k| k == KIND_LIST));
    let mut names: Vec<_> = lists
        .map(|r| (&r[crate::keys::ORDER], &r[crate::keys::LIST_NAME]))
        .collect();
    names.sort();
    let names: Vec<_> = names.into_iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(names, ["work", "Home"]);
    assert!(all.contains_key(&META_UUID));
}
