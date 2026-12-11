//! Sync through the bridge against real prio-servers, with a key format 1
//! account's `prio1:` key on the plain route (Allow Taskwarrior on). Skipped
//! locally when the binary is missing (`cargo build -p prio-server`). One
//! test: the bridge has one engine per process.

use prio_core::engine::{Command, CommandOutput, Engine, EngineConfig};
use prio_core::sync::{ServerUrl, SyncKey};
use prio_core::{ListKey, NewTask};
use prio_mobile::api::engine::*;
use prio_mobile::api::keys::{key_client_id, probe_server};
use prio_mobile::api::types::*;

#[tokio::test]
async fn sync_with_cli_roundtrip() {
    let (Some(srv), Some(empty)) = (
        prio_core::test_support::spawn_prio_server(false),
        prio_core::test_support::spawn_prio_server(false),
    ) else {
        return;
    };
    let url = srv.url.clone();
    let account = prio_core::test_support::Account::legacy(&srv).await;
    // The server the account moves to below holds it without data.
    account.legacy_on(&empty).await;
    let key = account.legacy_key().encode();
    let dir = tempfile::tempdir().unwrap();
    open_engine(dir.path().to_string_lossy().into_owned(), "UTC".into())
        .await
        .unwrap();
    let out = exec(CommandDto::AddTask(NewTaskDto {
        list: ListKeyDto::MyTasks,
        parent: None,
        title: "from the phone".into(),
        details: String::new(),
        when: None,
        deadline: None,
        starred: false,
        repeat: None,
    }))
    .await
    .unwrap();
    let CommandOutputDto::Task(id) = out else {
        panic!("expected Task");
    };
    sync(url.clone(), key.clone()).await.expect("phone sync");

    // A second engine (what the CLI is) joins the same account and sees it.
    let other_dir = tempfile::tempdir().unwrap();
    let other = Engine::open_sqlite(
        other_dir.path().to_path_buf(),
        EngineConfig { tz: chrono_tz::UTC },
    )
    .await
    .unwrap();
    let k = SyncKey::decode(&key).unwrap();
    let cfg = k.config(&ServerUrl::parse(&k.url).unwrap(), false);
    other.sync(cfg).await.expect("second sync");
    let seen = prio_core::views::list_view(
        &other.snapshot(),
        &ListKey::MyTasks,
        chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap(),
    )
    .unwrap();
    assert!(
        seen.open
            .iter()
            .any(|n| n.task.id.to_string() == id && n.task.title == "from the phone"),
        "task from the bridge engine is visible after sync"
    );
    // And the other way round.
    let CommandOutput::Task(_) = other
        .exec(Command::AddTask(NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: "from the cli".into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        }))
        .await
        .unwrap()
    else {
        panic!("expected Task");
    };
    other
        .sync(k.config(&ServerUrl::parse(&k.url).unwrap(), false))
        .await
        .unwrap();
    assert!(sync(url.clone(), key.clone()).await.unwrap().changed);
    let view = list_view(ListKeyDto::MyTasks, "2026-12-04".into()).unwrap();
    assert!(view.open.iter().any(|n| n.task.title == "from the cli"));

    // Moving to an empty server: the other device uploads, the phone's
    // history no longer matches, and the recovery (join with the same
    // account and a mode) takes the server's tasks.
    let id = key_client_id(key.clone()).unwrap();
    assert_eq!(
        probe_server(empty.url.clone(), id.clone()).await.unwrap(),
        ServerProbeDto::NoData
    );
    // The phone itself may not upload over an account that has data.
    assert_eq!(
        upload_to_server(url.clone(), key.clone())
            .await
            .unwrap_err()
            .kind,
        "invalid_input"
    );
    other
        .exec(Command::AddTask(NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: "only on the new server".into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        }))
        .await
        .unwrap();
    other
        .upload_to_server(k.config(&ServerUrl::parse(&empty.url).unwrap(), false))
        .await
        .unwrap();
    assert_eq!(
        probe_server(empty.url.clone(), id.clone()).await.unwrap(),
        ServerProbeDto::HasData
    );
    let err = sync(empty.url.clone(), key.clone()).await.unwrap_err();
    assert_eq!(err.kind, "history_mismatch");
    join(
        empty.url.clone(),
        key.clone(),
        Some(id),
        Some(JoinModeDto::KeepRemote),
    )
    .await
    .expect("recovery join");
    let view = list_view(ListKeyDto::MyTasks, "2026-12-04".into()).unwrap();
    assert!(
        view.open
            .iter()
            .any(|n| n.task.title == "only on the new server")
    );
    sync(empty.url.clone(), key).await.expect("keeps syncing");
}
