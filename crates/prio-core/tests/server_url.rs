//! The server URL setting against real sync servers: the probe, servers
//! without the account, the recovery calls and the move check.
//! Tests that need `PRIO_SYNC_URL` skip locally when it is unset; those
//! that need a second, empty server also skip without the
//! `taskchampion-sync-server` binary.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::join::JoinMode;
use prio_core::sync::{ServerProbe, ServerUrl, SyncConfig, SyncKey, check_moved, probe};
use prio_core::test_support::{
    http_server, redirect_server, redirect_server_with, spawn_sync_server, sync_url,
};
use prio_core::{ListKey, NewTask, PrioError, TaskStatus};
use std::collections::BTreeSet;
use uuid::Uuid;

const ROUTE: &str = "/v1/client/get-child-version/00000000-0000-0000-0000-000000000000";

fn url(s: &str) -> ServerUrl {
    ServerUrl::parse(s).unwrap()
}

fn cfg(key: &SyncKey, server: &str) -> SyncConfig {
    key.config(&url(server), false)
}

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

fn page(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

// ---- probe ----

#[tokio::test]
async fn probe_has_data_and_no_data() {
    let Some(base) = sync_url() else { return };
    let key = SyncKey::generate(&base);
    assert_eq!(probe(&url(&base), key.client_id).await, ServerProbe::NoData);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(
        probe(&url(&base), key.client_id).await,
        ServerProbe::HasData
    );
}

#[tokio::test]
async fn probe_unreachable() {
    let p = probe(&url("http://127.0.0.1:1"), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::Unreachable);
}

#[tokio::test]
async fn probe_html_200_is_not_a_sync_server() {
    let base = http_server(|_| page("200 OK", "text/html", "<html>hello</html>"));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::NotASyncServer);
}

/// Review focus 3: a site that 404s everywhere looks like a server without
/// the account. Accepted; the words for NoData don't claim a sync server.
#[tokio::test]
async fn probe_404_page_is_no_data() {
    let base = http_server(|_| page("404 Not Found", "text/html", "<html>nope</html>"));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::NoData);
}

/// 0.7.1 answers `410` for the nil parent once early versions are dropped.
#[tokio::test]
async fn probe_410_is_has_data() {
    let base = http_server(|_| page("410 Gone", "text/plain", ""));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::HasData);
}

#[tokio::test]
async fn probe_refused() {
    let base = http_server(|_| page("403 Forbidden", "text/plain", "unknown x-client-id"));
    let p = probe(&url(&base), Uuid::new_v4()).await;
    assert_eq!(p, ServerProbe::Refused);
}

#[tokio::test]
async fn same_account_on_a_second_url_keeps_data() {
    let Some(base) = sync_url() else { return };
    if !base.contains("127.0.0.1") {
        eprintln!("PRIO_SYNC_URL is not on 127.0.0.1; skipping");
        return;
    }
    let other = base.replace("127.0.0.1", "localhost");
    let key = SyncKey::generate(&base);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(
        probe(&url(&other), key.client_id).await,
        ServerProbe::HasData
    );
    add(&a, "two").await;
    a.sync(cfg(&key, &other)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
    assert_eq!(titles(&b).len(), 2);
}

// ---- servers without the account ----

/// A synced device with a local edit, pointed at a server without the
/// account. Unguarded, 0.7.1 would accept the upload chained to a parent it
/// never saw, and no Prio device could join the account there afterwards
/// (`410` for the nil parent). The guard stops it before anything uploads.
#[tokio::test]
async fn guard_stops_sync_to_a_server_without_the_account() {
    let Some(base) = sync_url() else { return };
    let Some(empty) = spawn_sync_server() else {
        return;
    };
    let key = SyncKey::generate(&base);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    add(&a, "two").await;
    let err = a.sync(cfg(&key, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, PrioError::UnknownAccount(_)), "{err:?}");
    assert_eq!(
        probe(&url(&empty.url), key.client_id).await,
        ServerProbe::NoData
    );
    // The device keeps its data, and the edit still reaches its own server.
    assert_eq!(titles(&a).len(), 2);
    a.sync(cfg(&key, &base)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
}

#[tokio::test]
async fn guard_allows_first_sync() {
    let Some(empty) = spawn_sync_server() else {
        return;
    };
    let key = SyncKey::generate(&empty.url);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &empty.url)).await.unwrap();
    // A later sync, with a non-nil parent, passes the check too.
    add(&a, "two").await;
    a.sync(cfg(&key, &empty.url)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &empty.url)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
    assert_eq!(titles(&b).len(), 2);
}

/// The same without a local edit: a plain sync uploads nothing, which is why
/// [`Engine::upload_to_server`] exists.
#[tokio::test]
async fn sync_without_local_changes_uploads_nothing() {
    let Some(base) = sync_url() else { return };
    let Some(empty) = spawn_sync_server() else {
        return;
    };
    let key = SyncKey::generate(&base);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    a.sync(cfg(&key, &empty.url)).await.unwrap();
    assert_eq!(
        probe(&url(&empty.url), key.client_id).await,
        ServerProbe::NoData
    );
    assert_eq!(titles(&a).len(), 1);
}

#[tokio::test]
async fn upload_to_empty_server() {
    let Some(base) = sync_url() else { return };
    let Some(empty) = spawn_sync_server() else {
        return;
    };
    let key = SyncKey::generate(&base);
    let a = device().await;
    add(&a, "one").await;
    add(&a, "two").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    // No local changes: everything is uploaded all the same.
    a.upload_to_server(cfg(&key, &empty.url)).await.unwrap();
    assert_eq!(
        probe(&url(&empty.url), key.client_id).await,
        ServerProbe::HasData
    );
    assert_eq!(titles(&a).len(), 2);
    let b = device().await;
    b.sync(cfg(&key, &empty.url)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
}

#[tokio::test]
async fn other_device_after_upload() {
    let Some(base) = sync_url() else { return };
    let Some(empty) = spawn_sync_server() else {
        return;
    };
    let key = SyncKey::generate(&base);
    let (a, b) = (device().await, device().await);
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    b.sync(cfg(&key, &base)).await.unwrap();
    add(&a, "only on the new server").await;
    a.upload_to_server(cfg(&key, &empty.url)).await.unwrap();

    let err = b.sync(cfg(&key, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, PrioError::HistoryMismatch(_)), "{err:?}");
    b.join(
        cfg(&key, &empty.url),
        Some(key.client_id),
        Some(JoinMode::KeepRemote),
    )
    .await
    .unwrap();
    assert_eq!(titles(&b), titles(&a));
    // And it keeps syncing there.
    add(&b, "from b").await;
    b.sync(cfg(&key, &empty.url)).await.unwrap();
    a.sync(cfg(&key, &empty.url)).await.unwrap();
    assert!(titles(&a).contains("from b"));
}

/// An upload to a server that holds the account's data is refused before
/// anything is rebuilt: the other device's tasks and this replica survive.
#[tokio::test]
async fn upload_refuses_a_server_with_data() {
    let Some(base) = sync_url() else { return };
    let key = SyncKey::generate(&base);
    let (a, b) = (device().await, device().await);
    add(&a, "from a").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    add(&b, "from b").await;
    b.join(cfg(&key, &base), None, Some(JoinMode::Merge))
        .await
        .unwrap();
    b.sync(cfg(&key, &base)).await.unwrap();
    add(&b, "local only").await;
    let before = titles(&b);
    let err = b.upload_to_server(cfg(&key, &base)).await.unwrap_err();
    assert!(
        matches!(&err, PrioError::InvalidInput(m) if m.contains("use join instead")),
        "{err:?}"
    );
    // Nothing was rebuilt: same tasks, and the unsynced one still syncs.
    assert_eq!(titles(&b), before);
    // The server still has everyone's tasks.
    b.sync(cfg(&key, &base)).await.unwrap();
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&a), titles(&b));
    assert!(
        ["from a", "from b", "local only"]
            .iter()
            .all(|t| titles(&a).contains(*t))
    );
}

// ---- server moves ----

/// TaskChampion's `reqwest` follows a `308` and re-sends POST bodies.
#[tokio::test]
async fn sync_follows_308() {
    let Some(base) = sync_url() else { return };
    let old = redirect_server(&base);
    let key = SyncKey::generate(&base);
    let a = device().await;
    add(&a, "through the redirect").await;
    a.sync(cfg(&key, &old)).await.unwrap();
    add(&a, "second version").await;
    a.sync(cfg(&key, &old)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
    assert_eq!(titles(&b).len(), 2);
}

async fn account_with_data(base: &str) -> SyncKey {
    let key = SyncKey::generate(base);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, base)).await.unwrap();
    key
}

#[tokio::test]
async fn check_moved_finds_new_base() {
    let Some(base) = sync_url() else { return };
    let key = account_with_data(&base).await;
    let old = redirect_server(&base);
    let moved = check_moved(&url(&old), key.client_id).await.unwrap();
    assert_eq!(moved, Some(url(&base)));
}

/// Review focus 1: only a `301`/`308` to the same route, keeping the scheme,
/// at a base that has the account, counts.
#[tokio::test]
async fn check_moved_rejects() {
    let Some(base) = sync_url() else { return };
    let key = account_with_data(&base).await;
    let b = base.trim_end_matches('/').to_string();
    let to = b.clone();
    let old = redirect_server_with(302, move |p| format!("{to}{p}"));
    assert_eq!(check_moved(&url(&old), key.client_id).await.unwrap(), None);

    let to = b.clone();
    let old = redirect_server_with(308, move |_| format!("{to}/login"));
    assert_eq!(check_moved(&url(&old), key.client_id).await.unwrap(), None);

    let to = b.clone();
    let old = redirect_server_with(308, move |_| format!("{to}{ROUTE}?next=1"));
    assert_eq!(check_moved(&url(&old), key.client_id).await.unwrap(), None);

    // The new base doesn't have the account.
    let old = redirect_server(&base);
    let stranger = Uuid::new_v4();
    assert_eq!(check_moved(&url(&old), stranger).await.unwrap(), None);
    // (https -> http is unit-tested in `sync.rs`.)
}

#[tokio::test]
async fn check_moved_on_a_normal_server_is_none() {
    let Some(base) = sync_url() else { return };
    let key = account_with_data(&base).await;
    assert_eq!(check_moved(&url(&base), key.client_id).await.unwrap(), None);
}

#[tokio::test]
async fn check_moved_unreachable_is_an_error() {
    let r = check_moved(&url("http://127.0.0.1:1"), Uuid::new_v4()).await;
    assert!(matches!(&r, Err(PrioError::SyncUnreachable(_))), "{r:?}");
}
