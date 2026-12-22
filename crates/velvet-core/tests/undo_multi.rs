//! Undo between two devices on the session route of a real velvet-server,
//! with seeded accounts. Skipped locally when the binary is missing
//! (`cargo build -p velvet-server`).
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use chrono::NaiveDate;
use std::collections::BTreeMap;
use taskchampion::SqliteStorage;
use taskchampion::storage::AccessMode;
use tempfile::TempDir;
use velvet_core::keys::MODIFIED;
use velvet_core::store::Store;
use velvet_core::sync::{ServerUrl, SyncConfig};
use velvet_core::test_support::{Account, Fault, fault_proxy, now, spawn_velvet_server, today};
use velvet_core::views::{list_view, lists};
use velvet_core::{
    Freq, ListKey, ListSummary, ListView, MoveTo, NewTask, RepeatEnd, RepeatRule, TaskId,
    TaskPatch, VelvetError, When,
};

const TZ: chrono_tz::Tz = chrono_tz::UTC;

struct Device {
    store: Store<SqliteStorage>,
    cfg: SyncConfig,
    _dir: TempDir,
}

impl Device {
    async fn new(key: &Account) -> Device {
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

    /// What the app shows: the lists, and each one's tasks.
    fn views(&self) -> (Vec<ListSummary>, Vec<ListView>) {
        let index = self.store.index();
        let all = lists(index, today(), now());
        let views = all
            .iter()
            .map(|l| list_view(index, &l.key, today(), now()).unwrap())
            .collect();
        (all, views)
    }

    fn open_titles(&self, list: &ListKey) -> Vec<String> {
        let view = list_view(self.store.index(), list, today(), now()).unwrap();
        view.open.into_iter().map(|n| n.task.title).collect()
    }

    async fn update(&mut self, id: TaskId, patch: TaskPatch) {
        self.store.update_task(id, patch).await.unwrap();
    }

    fn title(&self, id: TaskId) -> String {
        self.store.index().task(id).unwrap().title.clone()
    }

    fn when(&self, id: TaskId) -> Option<When> {
        self.store.index().task(id).unwrap().when.clone()
    }
}

/// Syncs both devices until each has what the other sent.
async fn settle(a: &mut Device, b: &mut Device) {
    a.sync().await;
    b.sync().await;
    a.sync().await;
    b.sync().await;
}

async fn pair(srv: &velvet_core::test_support::VelvetServer) -> (Account, Device, Device) {
    let k = Account::new(srv).await;
    let (a, b) = (Device::new(&k).await, Device::new(&k).await);
    (k, a, b)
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
        nag: None,
        priority: None,
        tags: vec![],
    }
}

fn titled(title: &str) -> TaskPatch {
    TaskPatch {
        title: Some(title.into()),
        ..Default::default()
    }
}

fn dated(day: u32) -> TaskPatch {
    let when = Some(Some(When::AllDay(
        NaiveDate::from_ymd_opt(2099, 5, day).unwrap(),
    )));
    TaskPatch {
        when,
        ..Default::default()
    }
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

fn named(name: &str) -> ListKey {
    ListKey::Named(name.into())
}

#[tokio::test]
async fn an_undo_reaches_the_other_device() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    for command in [
        "complete",
        "delete with subtasks",
        "move to another list",
        "rename list",
        "add task",
    ] {
        let (_k, mut a, mut b) = pair(&srv).await;
        a.store.create_list("Work").await.unwrap();
        a.store.create_list("Home").await.unwrap();
        let task = a
            .store
            .add_task(new_task(ListKey::MyTasks, "task"))
            .await
            .unwrap();
        let parent = a
            .store
            .add_task(new_task(named("Work"), "parent"))
            .await
            .unwrap();
        for title in ["sub1", "sub2"] {
            let sub = NewTask {
                parent: Some(parent),
                ..new_task(named("Work"), title)
            };
            a.store.add_task(sub).await.unwrap();
        }
        settle(&mut a, &mut b).await;
        let before = b.views();
        let records_before = b.records().await;
        assert_eq!(a.views(), before, "{command}");

        match command {
            "complete" => assert_eq!(a.store.complete(task).await.unwrap(), None),
            "delete with subtasks" => a.store.delete_task(parent).await.unwrap(),
            "move to another list" => {
                let to = MoveTo {
                    list: named("Home"),
                    parent: None,
                    after: None,
                };
                a.store.move_task(task, to).await.unwrap()
            }
            "rename list" => {
                a.store.rename_list(&named("Work"), "Job").await.unwrap();
            }
            "add task" => {
                let t = new_task(named("Home"), "new");
                a.store.add_task(t).await.unwrap();
            }
            _ => unreachable!(),
        }
        settle(&mut a, &mut b).await;
        assert_ne!(b.views(), before, "{command} changed nothing");
        assert_eq!(a.records().await, b.records().await, "{command}");

        assert!(a.store.undo().await.unwrap(), "{command}");
        settle(&mut a, &mut b).await;
        assert_eq!(a.records().await, b.records().await, "{command}");
        assert_eq!(b.views(), before, "{command}");
        assert_eq!(a.views(), before, "{command}");
        // Only an added task leaves a record behind, marked deleted.
        if command != "add task" {
            assert_eq!(b.records().await, records_before, "{command}");
        } else {
            let now = b.records().await;
            let extra: Vec<_> = now
                .iter()
                .filter(|(uuid, _)| !records_before.contains_key(*uuid))
                .collect();
            assert_eq!(extra.len(), 1, "{extra:?}");
            assert_eq!(extra[0].1["status"], "deleted");
            let same = now
                .iter()
                .all(|(u, r)| records_before.get(u).is_none_or(|b| b == r));
            assert!(same, "other records changed");
        }
    }
}

#[tokio::test]
async fn an_edit_elsewhere_to_the_same_field_wins() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (_k, mut a, mut b) = pair(&srv).await;
    let id = a
        .store
        .add_task(new_task(ListKey::MyTasks, "t"))
        .await
        .unwrap();
    settle(&mut a, &mut b).await;
    a.update(id, dated(8)).await;
    settle(&mut a, &mut b).await;
    b.update(id, dated(4)).await;
    settle(&mut a, &mut b).await;
    assert_eq!(a.when(id), b.when(id));
    let monday = b.when(id);
    assert_eq!(
        monday,
        Some(When::AllDay(NaiveDate::from_ymd_opt(2099, 5, 4).unwrap()))
    );

    let (records, ops) = (
        a.records().await,
        a.store.unsynced_operations().await.unwrap(),
    );
    assert!(!a.store.undo().await.unwrap());
    assert_eq!(a.records().await, records, "a refused undo wrote");
    assert_eq!(a.store.unsynced_operations().await.unwrap(), ops);
    settle(&mut a, &mut b).await;
    assert_eq!(a.when(id), monday);
    assert_eq!(b.when(id), monday);
    assert_eq!(a.records().await, b.records().await);
}

#[tokio::test]
async fn an_edit_elsewhere_to_another_field_stays() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (_k, mut a, mut b) = pair(&srv).await;
    let id = a
        .store
        .add_task(new_task(ListKey::MyTasks, "t"))
        .await
        .unwrap();
    settle(&mut a, &mut b).await;
    a.store.complete(id).await.unwrap();
    let details = Some("from B".to_string());
    b.update(
        id,
        TaskPatch {
            details,
            ..Default::default()
        },
    )
    .await;
    settle(&mut a, &mut b).await;

    assert!(a.store.undo().await.unwrap());
    settle(&mut a, &mut b).await;
    for d in [&a, &b] {
        assert_eq!(d.open_titles(&ListKey::MyTasks), ["t"]);
        assert_eq!(d.store.index().task(id).unwrap().details, "from B");
    }
    assert_eq!(a.records().await, b.records().await);
}

#[tokio::test]
async fn a_repeat_completed_twice_elsewhere_refuses() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (_k, mut a, mut b) = pair(&srv).await;
    let first = a
        .store
        .add_task(NewTask {
            when: Some(When::AllDay(NaiveDate::from_ymd_opt(2099, 5, 4).unwrap())),
            repeat: Some(daily()),
            ..new_task(ListKey::MyTasks, "water")
        })
        .await
        .unwrap();
    settle(&mut a, &mut b).await;
    let second = a.store.complete(first).await.unwrap().unwrap();
    settle(&mut a, &mut b).await;
    let third = b.store.complete(second).await.unwrap().unwrap();
    assert_ne!(third, second);
    settle(&mut a, &mut b).await;

    let (records, ops) = (
        a.records().await,
        a.store.unsynced_operations().await.unwrap(),
    );
    assert!(!a.store.undo().await.unwrap());
    assert_eq!(a.records().await, records, "a refused undo wrote");
    assert_eq!(a.store.unsynced_operations().await.unwrap(), ops);
    settle(&mut a, &mut b).await;
    for d in [&a, &b] {
        assert_eq!(d.open_titles(&ListKey::MyTasks), ["water"]);
        let open = list_view(d.store.index(), &ListKey::MyTasks, today(), now())
            .unwrap()
            .open;
        assert_eq!(open[0].task.id, third);
    }
    assert_eq!(a.records().await, b.records().await);
}

#[tokio::test]
async fn an_undo_survives_a_lost_answer() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (k, mut a, mut b) = pair(&srv).await;
    let id = a
        .store
        .add_task(new_task(ListKey::MyTasks, "before"))
        .await
        .unwrap();
    settle(&mut a, &mut b).await;

    // The upload reaches the server and the answer doesn't come back.
    let proxy = fault_proxy(&srv.url);
    let through_proxy = Account {
        server: ServerUrl::parse(&proxy.url).unwrap(),
        ..k.clone()
    };
    a.update(id, titled("after")).await;
    proxy.fail("add-version", Fault::LoseReply);
    let err = a.store.sync(&through_proxy.config(false)).await;
    assert!(err.is_err(), "the sync must fail: {err:?}");
    proxy.heal();
    // The server holds the edit.
    b.sync().await;
    assert_eq!(b.title(id), "after");

    assert!(a.store.undo().await.unwrap());
    assert_eq!(a.title(id), "before");
    settle(&mut a, &mut b).await;
    assert_eq!(a.title(id), "before");
    assert_eq!(b.title(id), "before");
    assert_eq!(a.records().await, b.records().await);
}

#[tokio::test]
async fn undo_while_offline_keeps_both_sides_right() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (k, mut a, mut b) = pair(&srv).await;
    let id = a
        .store
        .add_task(new_task(ListKey::MyTasks, "before"))
        .await
        .unwrap();
    settle(&mut a, &mut b).await;

    a.update(id, titled("after")).await;
    let mut dead = k.clone();
    dead.server = ServerUrl::parse("http://127.0.0.1:9").unwrap();
    let err = a.store.sync(&dead.config(false)).await.unwrap_err();
    assert!(matches!(err, VelvetError::SyncUnreachable(_)), "{err:?}");

    assert!(a.store.undo().await.unwrap());
    assert_eq!(a.title(id), "before");
    settle(&mut a, &mut b).await;
    assert_eq!(a.title(id), "before");
    assert_eq!(b.title(id), "before");
    assert_eq!(a.records().await, b.records().await);
}

/// A device's tasks with each tag: its name, the open ones and all of them.
fn tag_counts(d: &Device) -> Vec<(String, usize, usize)> {
    velvet_core::views::tags(d.store.index())
        .into_iter()
        .map(|t| (t.name, t.open_count, t.total_count))
        .collect()
}

/// Hundreds of tasks at once: after a sync, one Undo still takes back the
/// whole change, on both devices, unless a tag it wrote has changed since.
#[tokio::test]
async fn renaming_and_deleting_a_tag_on_hundreds_of_tasks_undoes_after_a_sync() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (_k, mut a, mut b) = pair(&srv).await;
    let tasks: Vec<serde_json::Value> = (0..400)
        .map(|n| {
            let done = n % 10 == 9;
            let mut tags = vec!["home"];
            if n % 4 == 0 {
                tags.push("errand");
            }
            serde_json::json!({
                "uuid": uuid::Uuid::from_u128(n + 1).to_string(),
                "description": format!("t{n}"),
                "status": if done { "completed" } else { "pending" },
                "tags": tags,
            })
        })
        .collect();
    let json = serde_json::to_string(&tasks).unwrap();
    a.store.import_taskwarrior(&json, true).await.unwrap();
    settle(&mut a, &mut b).await;
    let before = a.records().await;
    let count = |name: &str, open, total| (name.to_string(), open, total);
    let counted = [count("errand", 100, 100), count("home", 360, 400)];
    assert_eq!(tag_counts(&b), counted);

    let merge = a.store.rename_tag("home", "errand", true).await;
    assert_eq!(merge, Ok(400));
    settle(&mut a, &mut b).await;
    assert_eq!(tag_counts(&b), [count("errand", 360, 400)]);
    assert!(a.store.undo().await.unwrap());
    settle(&mut a, &mut b).await;
    assert_eq!(a.records().await, before);
    assert_eq!(b.records().await, before);

    // Another edit of one of the tasks doesn't stand in the way.
    assert_eq!(a.store.delete_tag("home").await, Ok(400));
    settle(&mut a, &mut b).await;
    let id = TaskId(uuid::Uuid::from_u128(1));
    b.update(id, titled("edited")).await;
    settle(&mut a, &mut b).await;
    assert!(a.store.undo().await.unwrap());
    settle(&mut a, &mut b).await;
    assert_eq!(tag_counts(&b), counted);
    assert_eq!(b.title(id), "edited");

    // One of the tags changing does: then nothing is undone.
    let rename = a.store.rename_tag("home", "house", false).await;
    assert_eq!(rename, Ok(400));
    settle(&mut a, &mut b).await;
    let patch = TaskPatch {
        remove_tags: vec!["house".into()],
        ..Default::default()
    };
    b.update(id, patch).await;
    settle(&mut a, &mut b).await;
    assert!(!a.store.undo().await.unwrap());
    assert_eq!(
        tag_counts(&a),
        [count("errand", 100, 100), count("house", 359, 399)]
    );
}

/// A tag added elsewhere while it is being renamed: what that device didn't
/// know about keeps the old name, and other tags are kept.
#[tokio::test]
async fn a_tag_added_offline_while_it_is_renamed_is_kept() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (_k, mut a, mut b) = pair(&srv).await;
    let tagged = |title: &str, tags: &[&str]| NewTask {
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..new_task(ListKey::MyTasks, title)
    };
    let both = a.store.add_task(tagged("both", &["home"])).await.unwrap();
    let bare = a.store.add_task(tagged("bare", &[])).await.unwrap();
    settle(&mut a, &mut b).await;

    assert_eq!(a.store.rename_tag("home", "house", false).await, Ok(1));
    let add = |tag: &str| TaskPatch {
        add_tags: vec![tag.into()],
        ..Default::default()
    };
    b.update(both, add("phone")).await;
    b.update(bare, add("home")).await;
    settle(&mut a, &mut b).await;
    for d in [&a, &b] {
        let tags = |id| d.store.index().task(id).unwrap().tags.clone();
        assert_eq!(tags(both), ["house", "phone"]);
        assert_eq!(tags(bare), ["home"]);
    }
    // Renaming it again takes that one too.
    assert_eq!(a.store.rename_tag("home", "house", true).await, Ok(1));
}
