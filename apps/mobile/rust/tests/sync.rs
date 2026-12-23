//! Session sync through the bridge against real velvet-servers, beside a
//! second engine (what the CLI is) on the same account: both directions,
//! the upload's refusal over data, and the history-mismatch recovery after
//! the account moves. Skipped locally when the binary is missing (`cargo build -p
//! velvet-server`). One test: the bridge has one engine per process.

use velvet_core::engine::{Command, CommandOutput, Engine, EngineConfig};
use velvet_core::test_support::Account;
use velvet_core::{ListKey, NewTask};
use velvet_mobile::api::account::probe_session;
use velvet_mobile::api::engine::*;
use velvet_mobile::api::types::*;

fn new_task(title: &str) -> NewTask {
    NewTask {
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
    }
}

/// The bridge's session config for `a`'s session.
fn cfg_of(a: &Account) -> SessionConfigDto {
    SessionConfigDto {
        server: a.server.as_str().to_string(),
        token: a.session.as_str().to_string(),
        client_id: a.client_id.to_string(),
        key: a.key.to_raw(),
        key_format: a.format as u8,
    }
}

#[tokio::test]
async fn session_sync_with_a_second_engine() {
    let (Some(srv), Some(empty)) = (
        velvet_core::test_support::spawn_velvet_server(),
        velvet_core::test_support::spawn_velvet_server(),
    ) else {
        return;
    };
    let phone = Account::new(&srv).await;
    // The server the account moves to below holds it without data.
    let moved = phone.on(&empty).await;
    let cli = phone.device().await;
    let cfg = cfg_of(&phone);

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
        nag: None,
        priority: None,
        tags: vec![],
    }))
    .await
    .unwrap();
    let CommandOutputDto::Task(id) = out else {
        panic!("expected Task");
    };
    sync_session(cfg.clone()).await.expect("phone sync");

    // A second engine on the same account sees it.
    let other_dir = tempfile::tempdir().unwrap();
    let other = Engine::open_sqlite(
        other_dir.path().to_path_buf(),
        EngineConfig { tz: chrono_tz::UTC },
    )
    .await
    .unwrap();
    other.sync(cli.config(false)).await.expect("second sync");
    let seen = velvet_core::views::list_view(
        &other.snapshot(),
        &ListKey::MyTasks,
        chrono::NaiveDate::from_ymd_opt(2026, 12, 4).unwrap(),
        chrono::Utc::now(),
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
        .exec(Command::AddTask(new_task("from the cli")))
        .await
        .unwrap()
    else {
        panic!("expected Task");
    };
    other.sync(cli.config(false)).await.unwrap();
    assert!(sync_session(cfg.clone()).await.unwrap().changed);
    let view = list_view(ListKeyDto::MyTasks, "2026-12-04".into()).unwrap();
    assert!(view.open.iter().any(|n| n.task.title == "from the cli"));

    // The phone may not upload over an account that has data.
    assert_eq!(
        upload_session(cfg.clone()).await.unwrap_err().kind,
        "invalid_input"
    );

    // Moving to an empty server: the other device uploads, the phone's
    // history no longer matches, and the recovery (join with a mode) takes
    // the server's tasks.
    let phone_there = cfg_of(&moved.device().await);
    assert_eq!(
        probe_session(phone_there.clone()).await.unwrap(),
        ServerProbeDto::NoData
    );
    other
        .exec(Command::AddTask(new_task("only on the new server")))
        .await
        .unwrap();
    other.upload_to_server(moved.config(false)).await.unwrap();
    assert_eq!(
        probe_session(phone_there.clone()).await.unwrap(),
        ServerProbeDto::HasData
    );
    let err = sync_session(phone_there.clone()).await.unwrap_err();
    assert_eq!(err.kind, "history_mismatch");
    join_session(
        phone_there.clone(),
        Some(phone.client_id.to_string()),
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
    sync_session(phone_there).await.expect("keeps syncing");
}
