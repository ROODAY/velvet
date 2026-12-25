//! The account API and session sync through the bridge, against a real
//! velvet-server. Skipped locally when the binary is missing (`cargo build -p
//! velvet-server`). One test: the bridge has one engine per process, so the
//! steps run in order.

use velvet_core::engine::{Engine, EngineConfig};
use velvet_core::key::{KeyFormat, parse_raw};
use velvet_core::sync::{ServerUrl, Session, SyncConfig};
use velvet_core::{ListKey, views};
use velvet_mobile::api::account::*;
use velvet_mobile::api::engine::*;
use velvet_mobile::api::types::*;

const PASSWORD: &str = "correct horse battery staple";

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
}

fn titles(e: &Engine) -> Vec<String> {
    views::list_view(
        &e.snapshot(),
        &ListKey::MyTasks,
        today(),
        chrono::Utc::now(),
    )
    .unwrap()
    .open
    .into_iter()
    .map(|n| n.task.title)
    .collect()
}

#[tokio::test]
async fn account_session_sync_and_rotation() {
    let Some(srv) = velvet_core::test_support::spawn_velvet_server() else {
        return;
    };
    let server = srv.url.clone();
    let dir = tempfile::tempdir().unwrap();
    open_engine(dir.path().to_string_lossy().into_owned(), "UTC".into())
        .await
        .unwrap();

    let info = account_info(server.clone()).await.unwrap();
    assert!(!info.version.is_empty());

    // Sign up; this device makes the key.
    let email = format!("t-{}@example.test", uuid::Uuid::new_v4());
    let signed = signup(
        server.clone(),
        email.clone(),
        PASSWORD.into(),
        "phone".into(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(signed.key_format, 2);
    let key = new_key();
    let cfg = SessionConfigDto {
        server: server.clone(),
        token: signed.token.clone(),
        client_id: signed.client_id.clone(),
        key: key.clone(),
        key_format: signed.key_format,
    };
    assert_eq!(
        check_session_key(cfg.clone()).await.unwrap(),
        KeyFoundDto::NoData
    );
    assert_eq!(
        probe_session(cfg.clone()).await.unwrap(),
        ServerProbeDto::NoData
    );

    // A task, uploaded through the session.
    exec(CommandDto::AddTask(NewTaskDto {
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
    join_session(cfg.clone(), None, None).await.unwrap();
    assert_eq!(
        check_session_key(cfg.clone()).await.unwrap(),
        KeyFoundDto::Unlocks
    );
    sync_session(cfg.clone()).await.unwrap();

    // Another device, set up with a pairing code, pulls it.
    let grant = pair(server.clone(), signed.token.clone()).await.unwrap();
    assert!(grant.expires_ms > 0);
    let link = pair_link(server.clone(), grant.grant.clone(), key.clone()).unwrap();
    let PairCodeDto::Pair {
        grant: code_grant,
        key: code_key,
        ..
    } = parse_pair_code(link).unwrap();
    assert_eq!(code_key, key);
    let other = redeem(server.clone(), code_grant, "cli".into())
        .await
        .unwrap();
    assert_eq!(other.client_id, signed.client_id);
    let other_dir = tempfile::tempdir().unwrap();
    let other_engine = Engine::open_sqlite(
        other_dir.path().to_path_buf(),
        EngineConfig { tz: chrono_tz::UTC },
    )
    .await
    .unwrap();
    let url = ServerUrl::parse(&server).unwrap();
    let other_cfg = SyncConfig::session(
        &url,
        &Session::new(other.token.clone()).unwrap(),
        signed.client_id.parse().unwrap(),
        &parse_raw(&key).unwrap(),
        KeyFormat::Raw,
        false,
    );
    other_engine.sync(other_cfg).await.unwrap();
    assert_eq!(titles(&other_engine), vec!["from the phone".to_string()]);
    let devices = sessions(server.clone(), signed.token.clone())
        .await
        .unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(devices.iter().filter(|s| s.current).count(), 1);

    // Replace the key.
    let pending = rotate_prepare(cfg.clone(), PASSWORD.into()).await.unwrap();
    assert_eq!(pending.old_client_id, signed.client_id);
    assert_ne!(pending.client_id, signed.client_id);
    assert_ne!(pending.key, key);
    let committed = rotate_commit(
        server.clone(),
        signed.token.clone(),
        PASSWORD.into(),
        pending.clone(),
    )
    .await
    .unwrap();
    assert_eq!(committed, CommittedDto::Done { key_format: 2 });

    // The commit signed the other device out.
    let other_bridge_cfg = SessionConfigDto {
        token: other.token.clone(),
        ..cfg.clone()
    };
    assert_eq!(
        sync_session(other_bridge_cfg).await.unwrap_err().kind,
        "signed_out"
    );
    let now = me(server.clone(), signed.token.clone()).await.unwrap();
    assert_eq!(now.client_id, pending.client_id);
    assert_eq!(now.email, email);

    // This device moves to the new key and history.
    let new_cfg = SessionConfigDto {
        client_id: pending.client_id.clone(),
        key: pending.key.clone(),
        ..cfg.clone()
    };
    rejoin(new_cfg.clone()).await.unwrap();
    sync_session(new_cfg).await.unwrap();

    // Clearing leaves no tasks.
    clear().await.unwrap();
    let left = list_view(ListKeyDto::MyTasks, "2026-12-11".into()).unwrap();
    assert!(left.open.is_empty() && left.completed.is_empty());
}
