//! Syncing through sessions on a real prio-server (`target/debug/prio-server`,
//! or `PRIO_SERVER_BIN`): devices, the key check, signed-out and rotation
//! errors, and the plain route behind the Taskwarrior switch. Skipped locally
//! when the binary is missing.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use prio_core::account::{AccountApi, ReqwestHttp};
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::key::{EncryptionKey, KeyFormat};
use prio_core::sync::{KeyCheck, ServerProbe, ServerUrl, SyncConfig, check_key, probe};
use prio_core::test_support::{Account, spawn_prio_server};
use prio_core::{ListKey, NewTask, PrioError, TaskStatus};
use std::collections::BTreeSet;

const WRONG_KEY: &str = "This key doesn't unlock this account's tasks.";

async fn device() -> Engine {
    Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap()
}

async fn add(e: &Engine, title: &str) {
    e.exec(Command::AddTask(NewTask {
        list: ListKey::MyTasks,
        parent: None,
        title: title.into(),
        details: String::new(),
        when: None,
        deadline: None,
        starred: false,
        repeat: None,
    }))
    .await
    .unwrap();
}

fn titles(e: &Engine) -> BTreeSet<String> {
    e.snapshot()
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted)
        .map(|t| t.title.clone())
        .collect()
}

fn api(a: &Account) -> AccountApi<ReqwestHttp> {
    AccountApi::new(a.server.clone(), ReqwestHttp::new().unwrap())
}

/// `a`'s session configuration with another key.
fn with_key(a: &Account, key: EncryptionKey) -> SyncConfig {
    Account { key, ..a.clone() }.config(true)
}

#[tokio::test]
async fn two_devices_sync_through_sessions() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = Account::new(&srv).await;
    let b = a.device().await;
    assert_ne!(a.session, b.session);
    let (ea, eb) = (device().await, device().await);
    add(&ea, "from a").await;
    assert!(ea.sync(a.config(false)).await.unwrap().sent);
    assert!(eb.sync(b.config(false)).await.unwrap().changed);
    assert!(titles(&eb).contains("from a"));
    add(&eb, "from b").await;
    eb.sync(b.config(false)).await.unwrap();
    assert!(ea.sync(a.config(false)).await.unwrap().changed);
    assert_eq!(titles(&ea), titles(&eb));
    assert_eq!(titles(&ea).len(), 2);
}

#[tokio::test]
async fn check_key_accepts_the_right_key_and_an_empty_account() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = Account::new(&srv).await;
    assert_eq!(check_key(&a.config(true)).await.unwrap(), KeyCheck::NoData);
    // An empty account can't tell keys apart.
    let other = with_key(&a, EncryptionKey::generate());
    assert_eq!(check_key(&other).await.unwrap(), KeyCheck::NoData);
    let e = device().await;
    add(&e, "one").await;
    e.sync(a.config(true)).await.unwrap();
    assert_eq!(check_key(&a.config(true)).await.unwrap(), KeyCheck::Unlocks);
    // The check uploads nothing: a second device sees only the one task.
    let f = device().await;
    f.sync(a.device().await.config(true)).await.unwrap();
    assert_eq!(titles(&f), BTreeSet::from(["one".to_string()]));
}

#[tokio::test]
async fn check_key_refuses_another_key() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = Account::new(&srv).await;
    let e = device().await;
    add(&e, "one").await;
    e.sync(a.config(true)).await.unwrap();
    let err = check_key(&with_key(&a, EncryptionKey::generate()))
        .await
        .unwrap_err();
    assert_eq!(err, PrioError::WrongKey);
    assert_eq!(err.to_string(), WRONG_KEY);
    // The right key still unlocks it.
    assert_eq!(check_key(&a.config(true)).await.unwrap(), KeyCheck::Unlocks);
}

#[tokio::test]
async fn check_key_after_snapshot_only_history() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    // Many versions with snapshots allowed: the server holds a snapshot.
    let a = Account::new(&srv).await;
    let e = device().await;
    for i in 0..5 {
        add(&e, &format!("task {i}")).await;
        e.sync(a.config(false)).await.unwrap();
    }
    assert_eq!(
        check_key(&a.config(false)).await.unwrap(),
        KeyCheck::Unlocks
    );
    let wrong = with_key(&a, EncryptionKey::generate());
    assert_eq!(check_key(&wrong).await.unwrap_err(), PrioError::WrongKey);

    // A history the nil version's child can't read (`410` for it): one
    // version chained to a parent the server never saw, and a snapshot of
    // it. Only the snapshot can tell the key.
    let b = Account::new(&srv).await;
    let cfg = b.config(false);
    let mut tc = taskchampion::ServerConfig::Remote {
        url: cfg.url.clone(),
        client_id: cfg.client_id,
        encryption_secret: cfg.secret.clone(),
    }
    .into_server()
    .await
    .unwrap();
    let (added, _) = tc
        .add_version(uuid::Uuid::new_v4(), b"history".to_vec())
        .await
        .unwrap();
    let taskchampion::server::AddVersionResult::Ok(version) = added else {
        panic!("the first version is accepted: {added:?}");
    };
    tc.add_snapshot(version, b"snapshot".to_vec())
        .await
        .unwrap();
    let gone = tc.get_child_version(uuid::Uuid::nil()).await.unwrap_err();
    assert!(gone.to_string().contains("410"), "{gone}");
    assert_eq!(check_key(&cfg).await.unwrap(), KeyCheck::Unlocks);
    let wrong = with_key(&b, EncryptionKey::generate());
    let err = check_key(&wrong).await.unwrap_err();
    assert_eq!(err, PrioError::WrongKey);
    assert_eq!(err.to_string(), WRONG_KEY);
}

#[tokio::test]
async fn real_signed_out_error_has_no_token() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = Account::new(&srv).await;
    let e = device().await;
    add(&e, "one").await;
    e.sync(a.config(true)).await.unwrap();
    api(&a).logout(&a.session).await.unwrap();
    add(&e, "two").await;
    let token = a.session.as_str();
    for err in [
        e.sync(a.config(true)).await.unwrap_err(),
        check_key(&a.config(true)).await.unwrap_err(),
    ] {
        assert_eq!(err, PrioError::SignedOut);
        assert_eq!(
            err.to_string(),
            "Signed out. Sign in again to keep syncing."
        );
        assert!(!err.to_string().contains(token));
        assert!(!format!("{err:?}").contains(token));
    }
    // The device keeps its tasks.
    assert_eq!(titles(&e).len(), 2);
}

#[tokio::test]
async fn writes_during_a_rotation_are_paused() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = Account::new(&srv).await;
    let b = a.device().await;
    let (ea, eb) = (device().await, device().await);
    add(&ea, "before").await;
    ea.sync(a.config(true)).await.unwrap();
    eb.sync(b.config(true)).await.unwrap();
    let pending = api(&a).rotate_begin(&a.session, &a.password).await.unwrap();
    assert_ne!(pending, a.client_id);
    add(&eb, "during").await;
    let err = eb.sync(b.config(true)).await.unwrap_err();
    assert_eq!(err, PrioError::RotationInProgress);
    assert_eq!(
        err.to_string(),
        "Sync paused: your encryption key is being replaced."
    );
    assert!(!format!("{err:?}").contains(b.session.as_str()));
    // Nothing was lost on B; reads still work.
    assert_eq!(titles(&eb).len(), 2);
    assert_eq!(check_key(&b.config(true)).await.unwrap(), KeyCheck::Unlocks);
    // Once the rotation is dropped, B's change goes up.
    api(&a).rotate_abort(&a.session, &a.password).await.unwrap();
    eb.sync(b.config(true)).await.unwrap();
    ea.sync(a.config(true)).await.unwrap();
    assert_eq!(titles(&ea), titles(&eb));
}

#[tokio::test]
async fn plain_route_still_works_with_the_taskwarrior_switch() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = Account::legacy(&srv).await.with_taskwarrior().await;
    assert_eq!(a.format, KeyFormat::Legacy);
    let key = a.legacy_key();
    let server = ServerUrl::parse(&key.url).unwrap();
    assert_eq!(probe(&server, key.client_id).await, ServerProbe::NoData);
    let (e1, e2) = (device().await, device().await);
    add(&e1, "over the plain route").await;
    e1.sync(key.config(&server, false)).await.unwrap();
    assert_eq!(probe(&server, key.client_id).await, ServerProbe::HasData);
    e2.sync(key.config(&server, false)).await.unwrap();
    assert_eq!(titles(&e2), titles(&e1));
    // The same tasks through the account's session: one key, both routes.
    let e3 = device().await;
    e3.sync(a.config(false)).await.unwrap();
    assert_eq!(titles(&e3), titles(&e1));
    assert_eq!(
        check_key(&a.config(false)).await.unwrap(),
        KeyCheck::Unlocks
    );
    // Switched off, the plain route refuses the client id.
    assert!(!api(&a).set_taskwarrior(&a.session, false).await.unwrap());
    assert_eq!(probe(&server, key.client_id).await, ServerProbe::Refused);
    add(&e1, "after the switch").await;
    let err = e1.sync(key.config(&server, false)).await.unwrap_err();
    assert!(matches!(err, PrioError::SyncRejected(_)), "{err:?}");
}

/// Under accounts, the empty target of an upload is an account without
/// data: here a fresh one on a second server.
#[tokio::test]
async fn upload_to_a_fresh_account_on_a_second_server() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let (a, b) = (Account::new(&s1).await, Account::new(&s2).await);
    let e = device().await;
    add(&e, "one").await;
    add(&e, "two").await;
    e.sync(a.config(false)).await.unwrap();
    assert_eq!(check_key(&b.config(false)).await.unwrap(), KeyCheck::NoData);
    e.upload_to_server(b.config(false)).await.unwrap();
    assert_eq!(
        check_key(&b.config(false)).await.unwrap(),
        KeyCheck::Unlocks
    );
    let f = device().await;
    f.sync(b.device().await.config(false)).await.unwrap();
    assert_eq!(titles(&f), titles(&e));
    assert_eq!(titles(&f).len(), 2);
}
