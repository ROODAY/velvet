//! Multi-replica tests against a real taskchampion-sync-server.
//! Skipped locally when `PRIO_SYNC_URL` is unset.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use chrono::NaiveDate;
use prio_core::store::Store;
use prio_core::sync::{SyncConfig, SyncKey};
use prio_core::test_support::sync_url;
use prio_core::views::{list_view, lists};
use prio_core::{Freq, ListKey, MoveTo, NewTask, PrioError, RepeatEnd, RepeatRule, When};
use prio_core::{TaskId, TaskPatch};
use taskchampion::SqliteStorage;
use taskchampion::storage::AccessMode;
use tempfile::TempDir;

const TZ: chrono_tz::Tz = chrono_tz::UTC;

struct Device {
    store: Store<SqliteStorage>,
    cfg: SyncConfig,
    _dir: TempDir,
}

impl Device {
    async fn new(key: &SyncKey) -> Device {
        let dir = TempDir::new().unwrap();
        let storage = SqliteStorage::new(dir.path(), AccessMode::ReadWrite, true)
            .await
            .unwrap();
        Device {
            store: Store::open(storage, TZ).await.unwrap(),
            cfg: key.config(false),
            _dir: dir,
        }
    }
    async fn sync(&mut self) {
        self.store.sync(&self.cfg).await.unwrap();
    }
}

fn key(url: &str) -> SyncKey {
    SyncKey::generate(url)
}

fn new_task(list: ListKey, title: &str) -> NewTask {
    NewTask {
        list,
        parent: None,
        title: title.into(),
        details: String::new(),
        when: None,
        deadline: None,
        starred: false,
        repeat: None,
    }
}

fn titles(d: &Device, list: &ListKey) -> Vec<String> {
    list_view(d.store.index(), list, prio_core::test_support::today())
        .unwrap()
        .open
        .iter()
        .map(|n| n.task.title.clone())
        .collect()
}

#[tokio::test]
async fn edits_to_different_fields_both_survive() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let (mut a, mut b) = (Device::new(&k).await, Device::new(&k).await);
    let id = a
        .store
        .add_task(new_task(ListKey::MyTasks, "old"))
        .await
        .unwrap();
    a.sync().await;
    b.sync().await;
    a.store
        .update_task(
            id,
            TaskPatch {
                title: Some("new".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    b.store
        .update_task(
            id,
            TaskPatch {
                starred: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    a.sync().await;
    b.sync().await;
    a.sync().await;
    for d in [&a, &b] {
        let t = prio_core::views::task(d.store.index(), id).unwrap();
        assert_eq!(t.title, "new");
        assert!(t.starred);
    }
}

#[tokio::test]
async fn offline_complete_same_repeating_instance_yields_one_successor() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let (mut a, mut b) = (Device::new(&k).await, Device::new(&k).await);
    let id = a
        .store
        .add_task(NewTask {
            when: Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 5, 4).unwrap())),
            repeat: Some(RepeatRule {
                freq: Freq::Daily,
                interval: 1,
                weekdays: vec![],
                monthly: None,
                end: RepeatEnd::Never,
            }),
            ..new_task(ListKey::MyTasks, "water plants")
        })
        .await
        .unwrap();
    a.sync().await;
    b.sync().await;
    let sa = a.store.complete(id).await.unwrap().unwrap();
    let sb = b.store.complete(id).await.unwrap().unwrap();
    assert_eq!(sa, sb);
    a.sync().await;
    b.sync().await;
    a.sync().await;
    for d in [&a, &b] {
        let v = list_view(
            d.store.index(),
            &ListKey::MyTasks,
            prio_core::test_support::today(),
        )
        .unwrap();
        assert_eq!(v.open.len(), 1);
        assert_eq!(v.open[0].task.id, sa);
    }
}

#[tokio::test]
async fn concurrent_reorder_keeps_all_tasks() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let (mut a, mut b) = (Device::new(&k).await, Device::new(&k).await);
    let mut ids: Vec<TaskId> = vec![];
    for t in ["t1", "t2", "t3", "t4"] {
        let after = ids.last().copied();
        let id = a
            .store
            .add_task(new_task(ListKey::MyTasks, t))
            .await
            .unwrap();
        a.store
            .move_task(
                id,
                MoveTo {
                    list: ListKey::MyTasks,
                    parent: None,
                    after,
                },
            )
            .await
            .unwrap();
        ids.push(id);
    }
    a.sync().await;
    b.sync().await;
    let top = || MoveTo {
        list: ListKey::MyTasks,
        parent: None,
        after: None,
    };
    a.store.move_task(ids[2], top()).await.unwrap();
    b.store.move_task(ids[3], top()).await.unwrap();
    a.sync().await;
    b.sync().await;
    a.sync().await;
    let (ta, tb) = (titles(&a, &ListKey::MyTasks), titles(&b, &ListKey::MyTasks));
    assert_eq!(ta, tb);
    let mut sorted = ta.clone();
    sorted.sort();
    assert_eq!(sorted, ["t1", "t2", "t3", "t4"]);
}

#[tokio::test]
async fn rename_with_offline_add_surfaces_old_name() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let (mut a, mut b) = (Device::new(&k).await, Device::new(&k).await);
    let work = a.store.create_list("Work").await.unwrap();
    a.sync().await;
    b.sync().await;
    a.store.rename_list(&work, "Job").await.unwrap();
    let id = b
        .store
        .add_task(new_task(ListKey::Named("Work".into()), "offline task"))
        .await
        .unwrap();
    a.sync().await;
    b.sync().await;
    a.sync().await;
    for d in [&a, &b] {
        let names: Vec<String> = lists(d.store.index(), prio_core::test_support::today())
            .into_iter()
            .map(|l| l.name)
            .collect();
        assert!(names.contains(&"Job".to_string()), "{names:?}");
        assert!(names.contains(&"Work".to_string()), "{names:?}");
        let t = prio_core::views::task(d.store.index(), id).unwrap();
        assert_eq!(t.title, "offline task");
        assert_eq!(titles(d, &ListKey::Named("Work".into())), ["offline task"]);
    }
}

#[tokio::test]
async fn concurrent_same_list_name_collapses() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let (mut a, mut b) = (Device::new(&k).await, Device::new(&k).await);
    a.store.create_list("Shopping").await.unwrap();
    b.store.create_list("Shopping").await.unwrap();
    a.sync().await;
    b.sync().await;
    a.sync().await;
    for d in [&a, &b] {
        let n = lists(d.store.index(), prio_core::test_support::today())
            .into_iter()
            .filter(|l| l.name == "Shopping")
            .count();
        assert_eq!(n, 1);
    }
}

#[tokio::test]
async fn sync_errors_are_typed_and_harmless() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let mut a = Device::new(&k).await;
    a.store.create_list("Work").await.unwrap();
    a.sync().await;

    let mut b = Device::new(&k).await;
    let before = b.store.index().clone();

    // Unreachable server.
    let mut dead = k.clone();
    dead.url = "http://127.0.0.1:9".into();
    let err = b.store.sync(&dead.config(false)).await.unwrap_err();
    assert!(matches!(err, PrioError::SyncUnreachable(_)), "{err:?}");
    assert_eq!(*b.store.index(), before);

    // Wrong secret on a client id that has data.
    let mut wrong = k.clone();
    wrong.secret = [7u8; 32];
    let err = b.store.sync(&wrong.config(false)).await.unwrap_err();
    assert!(matches!(err, PrioError::SyncRejected(_)), "{err:?}");
    assert_eq!(*b.store.index(), before);

    // A correct sync still works.
    let out = b.store.sync(&k.config(false)).await.unwrap();
    assert!(out.changed);
    assert_eq!(
        lists(b.store.index(), prio_core::test_support::today()).len(),
        2
    );
    // Nothing new: unchanged.
    assert!(!b.store.sync(&k.config(false)).await.unwrap().changed);
}

#[tokio::test]
async fn sync_complete_uncomplete_repeating_converges() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let (mut a, mut b) = (Device::new(&k).await, Device::new(&k).await);
    let id = a
        .store
        .add_task(NewTask {
            when: Some(When::AllDay(NaiveDate::from_ymd_opt(2026, 5, 4).unwrap())),
            repeat: Some(RepeatRule {
                freq: Freq::Daily,
                interval: 1,
                weekdays: vec![],
                monthly: None,
                end: RepeatEnd::Never,
            }),
            ..new_task(ListKey::MyTasks, "water plants")
        })
        .await
        .unwrap();
    a.sync().await;
    b.sync().await;
    // Both complete it offline; A then changes its mind.
    let succ = a.store.complete(id).await.unwrap().unwrap();
    assert_eq!(b.store.complete(id).await.unwrap(), Some(succ));
    a.store.uncomplete(id).await.unwrap();
    a.sync().await;
    b.sync().await;
    a.sync().await;
    b.sync().await;

    // Far-future "today" so a surviving successor is visible.
    let today = prio_core::test_support::today();
    let open_ids = |d: &Device| -> Vec<TaskId> {
        let mut v: Vec<TaskId> = list_view(d.store.index(), &ListKey::MyTasks, today)
            .unwrap()
            .open
            .iter()
            .map(|n| n.task.id)
            .collect();
        v.sort_by_key(|t| t.0);
        v
    };
    let (oa, ob) = (open_ids(&a), open_ids(&b));
    assert_eq!(oa, ob, "replicas disagree");
    // Exactly one open instance of the series, whichever way the race went.
    assert_eq!(oa.len(), 1, "open instances: {oa:?}");
    let st = |d: &Device, t: TaskId| d.store.index().task(t).map(|r| r.status);
    assert_eq!(st(&a, id), st(&b, id));
    assert_eq!(st(&a, succ), st(&b, succ));
}

#[tokio::test]
async fn probe_new_key_is_empty_and_uploads_nothing() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    for _ in 0..2 {
        let p = prio_core::join::probe_remote(&k.config(false))
            .await
            .unwrap();
        assert!(!p.has_data);
        assert!(p.record_uuids.is_empty());
        assert!(p.meta.is_none());
    }
    // Nothing was uploaded: a new device's first sync pulls nothing and,
    // having only its default meta, sees no change.
    let mut d = Device::new(&k).await;
    let out = d.store.sync(&d.cfg).await.unwrap();
    assert!(!out.changed);
    // The probe did not leave a version behind that a device's own
    // state differs from: the server has only this device's meta.
    let p = prio_core::join::probe_remote(&k.config(false))
        .await
        .unwrap();
    assert!(!p.has_data);
    assert!(p.record_uuids.is_empty(), "meta is excluded from the uuids");
}

#[tokio::test]
async fn probe_sees_tasks_and_deletes() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let mut a = Device::new(&k).await;
    let id = a
        .store
        .add_task(new_task(ListKey::MyTasks, "t"))
        .await
        .unwrap();
    a.sync().await;
    let p = prio_core::join::probe_remote(&k.config(false))
        .await
        .unwrap();
    assert!(p.has_data);
    assert_eq!((p.tasks, p.lists), (1, 0));
    assert!(p.record_uuids.contains(&id.0));
    a.store.delete_task(id).await.unwrap();
    a.sync().await;
    let p = prio_core::join::probe_remote(&k.config(false))
        .await
        .unwrap();
    assert!(!p.has_data);
    assert_eq!((p.tasks, p.lists), (0, 0));
    assert!(p.record_uuids.contains(&id.0), "deleted records are listed");
}

#[tokio::test]
async fn probe_reports_meta_and_lists() {
    let Some(url) = sync_url() else { return };
    let k = key(&url);
    let mut a = Device::new(&k).await;
    a.store
        .rename_list(&ListKey::MyTasks, "Inbox")
        .await
        .unwrap();
    a.store.create_list("Work").await.unwrap();
    a.sync().await;
    let p = prio_core::join::probe_remote(&k.config(false))
        .await
        .unwrap();
    assert_eq!(
        p.meta.as_ref().unwrap().my_tasks_name.as_deref(),
        Some("Inbox")
    );
    assert_eq!(p.lists, 1);
    let names: Vec<&str> = p.list_entries.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"work"), "{names:?}");
    assert_eq!(names.len(), 1);
}
