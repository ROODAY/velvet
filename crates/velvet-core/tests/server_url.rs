//! The server URL setting against real sync servers: the probe, servers
//! without the account, the recovery calls and the move check.
//! These tests sync each account's session route at any base URL (the
//! account's server, another name for it, or a proxy or redirect in front of
//! it). Each test has its own velvet-servers; skipped locally when the binary
//! is missing (`cargo build -p velvet-server`).
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use std::collections::BTreeSet;
use uuid::Uuid;
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::join::JoinMode;
use velvet_core::sync::{
    ServerProbe, ServerUrl, SyncConfig, check_moved_session, probe, session_url,
};
use velvet_core::test_support::{
    Account, Fault, FaultProxy, PlainClient, VelvetServer, fault_proxy, http_server,
    redirect_server, redirect_server_with, spawn_velvet_server,
    spawn_velvet_server_with_accounts_of,
};
use velvet_core::{ListKey, NewTask, TaskStatus, VelvetError};

const ROUTE: &str = "/v1/client/get-child-version/00000000-0000-0000-0000-000000000000";

fn url(s: &str) -> ServerUrl {
    ServerUrl::parse(s).unwrap()
}

/// `key`'s session configuration with `server` as the base.
fn cfg(key: &Account, server: &str) -> SyncConfig {
    SyncConfig::session(
        &url(server),
        &key.session,
        key.client_id,
        &key.key,
        key.format,
        false,
    )
}

/// [`probe`] of `key`'s session route with `server` as the base.
async fn probe_at(key: &Account, server: &str) -> ServerProbe {
    probe(&session_url(&url(server), &key.session), key.client_id).await
}

/// Two servers; the second holds the first one's account without its data
/// (a server the account moves to, before the upload). Returns the servers,
/// the account on the first and the same account on the second.
async fn two_servers() -> Option<(VelvetServer, VelvetServer, Account, Account)> {
    let a = spawn_velvet_server()?;
    let key = Account::new(&a).await;
    let x = spawn_velvet_server_with_accounts_of(&a)?;
    let moved = key.moved_to(&x);
    Some((a, x, key, moved))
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
        nag: None,
        priority: None,
        tags: vec![],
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
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = Account::new(&srv).await;
    assert_eq!(probe_at(&key, &base).await, ServerProbe::NoData);
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(probe_at(&key, &base).await, ServerProbe::HasData);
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
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let other = base.replace("127.0.0.1", "localhost");
    let key = Account::new(&srv).await;
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(probe_at(&key, &other).await, ServerProbe::HasData);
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
/// never saw, and no Velvet device could join the account there afterwards
/// (`410` for the nil parent). The guard stops it before anything uploads.
#[tokio::test]
async fn guard_stops_sync_to_a_server_without_the_account() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    let base = srv.url.clone();
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    add(&a, "two").await;
    let err = a.sync(cfg(&moved, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, VelvetError::UnknownAccount(_)), "{err:?}");
    assert_eq!(probe_at(&moved, &empty.url).await, ServerProbe::NoData);
    // The device keeps its data, and the edit still reaches its own server.
    assert_eq!(titles(&a).len(), 2);
    a.sync(cfg(&key, &base)).await.unwrap();
    let b = device().await;
    b.sync(cfg(&key, &base)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
}

#[tokio::test]
async fn guard_allows_first_sync() {
    let Some(empty) = spawn_velvet_server() else {
        return;
    };
    let key = Account::new(&empty).await;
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
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    let base = srv.url.clone();
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    // And doesn't say that it synced.
    let err = a.sync(cfg(&moved, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, VelvetError::UnknownAccount(_)), "{err:?}");
    assert_eq!(probe_at(&moved, &empty.url).await, ServerProbe::NoData);
    assert_eq!(titles(&a).len(), 1);
}

#[tokio::test]
async fn upload_to_empty_server() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    let base = srv.url.clone();
    let a = device().await;
    add(&a, "one").await;
    add(&a, "two").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    // No local changes: everything is uploaded all the same.
    a.upload_to_server(cfg(&moved, &empty.url)).await.unwrap();
    assert_eq!(probe_at(&moved, &empty.url).await, ServerProbe::HasData);
    assert_eq!(titles(&a).len(), 2);
    let b = device().await;
    b.sync(cfg(&moved, &empty.url)).await.unwrap();
    assert_eq!(titles(&b), titles(&a));
}

#[tokio::test]
async fn other_device_after_upload() {
    let Some((srv, empty, key, moved)) = two_servers().await else {
        return;
    };
    assert_eq!(moved.client_id, key.client_id, "the same account");
    let base = srv.url.clone();
    let (a, b) = (device().await, device().await);
    add(&a, "one").await;
    a.sync(cfg(&key, &base)).await.unwrap();
    b.sync(cfg(&key, &base)).await.unwrap();
    add(&a, "only on the new server").await;
    a.upload_to_server(cfg(&moved, &empty.url)).await.unwrap();

    let err = b.sync(cfg(&moved, &empty.url)).await.unwrap_err();
    assert!(matches!(&err, VelvetError::HistoryMismatch(_)), "{err:?}");
    b.join(
        cfg(&moved, &empty.url),
        Some(key.client_id),
        Some(JoinMode::KeepRemote),
    )
    .await
    .unwrap();
    assert_eq!(titles(&b), titles(&a));
    // And it keeps syncing there.
    add(&b, "from b").await;
    b.sync(cfg(&moved, &empty.url)).await.unwrap();
    a.sync(cfg(&moved, &empty.url)).await.unwrap();
    assert!(titles(&a).contains("from b"));
}

/// An upload to a server that holds the account's data is refused before
/// anything is rebuilt: the other device's tasks and this replica survive.
#[tokio::test]
async fn upload_refuses_a_server_with_data() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = Account::new(&srv).await;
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
        matches!(&err, VelvetError::InvalidInput(m) if m.contains("use join instead")),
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
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let old = redirect_server(&base);
    let key = Account::new(&srv).await;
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

async fn account_with_data(srv: &VelvetServer) -> Account {
    let key = Account::new(srv).await;
    let a = device().await;
    add(&a, "one").await;
    a.sync(cfg(&key, &srv.url)).await.unwrap();
    key
}

#[tokio::test]
async fn check_moved_finds_new_base() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = account_with_data(&srv).await;
    let old = redirect_server(&base);
    let moved = check_moved_session(&url(&old), &key.session, key.client_id)
        .await
        .unwrap();
    assert_eq!(moved, Some(url(&base)));
}

/// Review focus 1: only a `301`/`308` to the same route, keeping the scheme,
/// at a base that has the account, counts.
#[tokio::test]
async fn check_moved_rejects() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = account_with_data(&srv).await;
    let b = base.trim_end_matches('/').to_string();
    let moved = |old: String, a: &Account| {
        let (session, id) = (a.session.clone(), a.client_id);
        async move { check_moved_session(&url(&old), &session, id).await.unwrap() }
    };
    let to = b.clone();
    let old = redirect_server_with(302, move |p| format!("{to}{p}"));
    assert_eq!(moved(old, &key).await, None);

    let to = b.clone();
    let old = redirect_server_with(308, move |_| format!("{to}/login"));
    assert_eq!(moved(old, &key).await, None);

    let to = b.clone();
    let old = redirect_server_with(308, move |p| format!("{to}{p}?next=1"));
    assert_eq!(moved(old, &key).await, None);

    // The token must move too: the route without it isn't the move.
    let to = b.clone();
    let old = redirect_server_with(308, move |_| format!("{to}{ROUTE}"));
    assert_eq!(moved(old, &key).await, None);

    // The new base doesn't have the account's data.
    let old = redirect_server(&base);
    assert_eq!(moved(old, &Account::new(&srv).await).await, None);
    // (https -> http is unit-tested in `sync.rs`.)
}

#[tokio::test]
async fn check_moved_on_a_normal_server_is_none() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let base = srv.url.clone();
    let key = account_with_data(&srv).await;
    assert_eq!(
        check_moved_session(&url(&base), &key.session, key.client_id)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn check_moved_unreachable_is_none() {
    let session = velvet_core::sync::Session::new("a".repeat(43)).unwrap();
    let r = check_moved_session(&url("http://127.0.0.1:1"), &session, Uuid::new_v4()).await;
    assert_eq!(r, Ok(None));
}

// ---- an upload that didn't finish (the pending-upload marker) ----

fn kind(r: &Result<velvet_core::sync::SyncOutcome, VelvetError>) -> &'static str {
    match r {
        Ok(_) => "ok",
        Err(e) => e.kind(),
    }
}

async fn delete(e: &Engine, title: &str) {
    let id = e
        .snapshot()
        .tasks
        .iter()
        .find(|(_, t)| t.title == title)
        .map(|(id, _)| *id)
        .expect("the task exists");
    e.exec(Command::DeleteTask { id }).await.unwrap();
}

/// Old server A with tasks "one" and "two" from device `d`; a second device
/// deleted "two" there after `d` last synced. Then `d`'s upload to a new,
/// empty server (behind a proxy failing as `fault` says) fails after the
/// rebuild. Returns (A, the new server, its proxy, the account on A, the
/// one on the new server, d).
async fn failed_upload(
    route: &str,
    fault: Fault,
) -> Option<(
    VelvetServer,
    VelvetServer,
    FaultProxy,
    Account,
    Account,
    Engine,
)> {
    let (a, x, key, moved) = two_servers().await?;
    let proxy = fault_proxy(&x.url);
    let d = device().await;
    add(&d, "one").await;
    add(&d, "two").await;
    d.sync(cfg(&key, &a.url)).await.unwrap();
    let other = device().await;
    other.join(cfg(&key, &a.url), None, None).await.unwrap();
    delete(&other, "two").await;
    other.sync(cfg(&key, &a.url)).await.unwrap();

    proxy.fail(route, fault);
    let r = d.upload_to_server(cfg(&moved, &proxy.url)).await;
    assert!(r.is_err(), "the upload must fail: {r:?}");
    proxy.heal();
    Some((a, x, proxy, key, moved, d))
}

/// What a fresh device sees on `server`.
async fn server_titles(key: &Account, server: &str) -> BTreeSet<String> {
    let fresh = device().await;
    fresh.join(cfg(key, server), None, None).await.unwrap();
    titles(&fresh)
}

#[tokio::test]
async fn after_a_failed_upload_the_old_server_is_refused() {
    let Some((a, _x, proxy, key, _moved, d)) = failed_upload("add-version", Fault::Refuse).await
    else {
        return;
    };
    assert_eq!(d.pending_upload().await.unwrap(), Some(proxy.url.clone()));
    // A plain sync, a same-account join and a merge to A are all refused:
    // the rebuilt replica would replay "two" over the other device's delete.
    let r = d.sync(cfg(&key, &a.url)).await;
    assert_eq!(kind(&r), "upload_pending", "{r:?}");
    let r = d.join(cfg(&key, &a.url), Some(key.client_id), None).await;
    assert_eq!(kind(&r), "upload_pending", "{r:?}");
    let r = d
        .join(
            cfg(&key, &a.url),
            Some(key.client_id),
            Some(JoinMode::Merge),
        )
        .await;
    assert_eq!(kind(&r), "upload_pending", "{r:?}");
    let msg = r.unwrap_err().to_string();
    assert!(
        msg.contains(&proxy.url) && msg.contains("hasn't finished"),
        "{msg}"
    );
    // A is as the other device left it.
    assert_eq!(
        server_titles(&key, &a.url).await,
        BTreeSet::from(["one".into()])
    );
}

#[tokio::test]
async fn after_a_failed_upload_syncing_the_new_server_retries_it() {
    let Some((_a, _x, proxy, _key, moved, d)) = failed_upload("add-version", Fault::Refuse).await
    else {
        return;
    };
    // Trailing slash and spaces: the same server.
    let r = d.sync(cfg(&moved, &format!(" {}/ ", proxy.url))).await;
    assert_eq!(kind(&r), "ok", "{r:?}");
    assert_eq!(d.pending_upload().await.unwrap(), None);
    assert_eq!(titles(&d), BTreeSet::from(["one".into(), "two".into()]));
    assert_eq!(server_titles(&moved, &proxy.url).await, titles(&d));
}

/// The new server got the upload but the sync failed after it (here, the
/// snapshot): the retry finds this device's own history there and syncs.
#[tokio::test]
async fn retry_after_a_partly_finished_upload() {
    let Some((_a, _x, proxy, _key, moved, d)) = failed_upload("add-snapshot", Fault::Refuse).await
    else {
        return;
    };
    assert_eq!(probe_at(&moved, &proxy.url).await, ServerProbe::HasData);
    let r = d.sync(cfg(&moved, &proxy.url)).await;
    assert_eq!(kind(&r), "ok", "{r:?}");
    assert_eq!(d.pending_upload().await.unwrap(), None);
    assert_eq!(server_titles(&moved, &proxy.url).await, titles(&d));
    assert_eq!(titles(&d).len(), 2);
}

/// The upload reached the new server but its reply was lost, so this device
/// can't tell the history there is its own: it refuses to sync, and "Use
/// the server's tasks" gets the uploaded tasks back.
#[tokio::test]
async fn lost_upload_reply_is_refused_then_keep_remote_recovers() {
    let Some((_a, _x, proxy, key, moved, d)) = failed_upload("add-version", Fault::LoseReply).await
    else {
        return;
    };
    assert_eq!(moved.client_id, key.client_id, "the same account");
    let r = d.sync(cfg(&moved, &proxy.url)).await;
    assert_eq!(kind(&r), "invalid_input", "{r:?}");
    d.join(
        cfg(&moved, &proxy.url),
        Some(key.client_id),
        Some(JoinMode::KeepRemote),
    )
    .await
    .unwrap();
    assert_eq!(d.pending_upload().await.unwrap(), None);
    assert_eq!(titles(&d), BTreeSet::from(["one".into(), "two".into()]));
    d.sync(cfg(&moved, &proxy.url)).await.unwrap();
}

/// "Use the server's tasks" on the old server drops the rebuilt replica and
/// clears the marker.
#[tokio::test]
async fn keep_remote_clears_the_pending_upload() {
    let Some((a, _x, _proxy, key, _moved, d)) = failed_upload("add-version", Fault::Refuse).await
    else {
        return;
    };
    d.join(
        cfg(&key, &a.url),
        Some(key.client_id),
        Some(JoinMode::KeepRemote),
    )
    .await
    .unwrap();
    assert_eq!(d.pending_upload().await.unwrap(), None);
    assert_eq!(titles(&d), BTreeSet::from(["one".into()]));
    d.sync(cfg(&key, &a.url)).await.unwrap();
    assert_eq!(
        server_titles(&key, &a.url).await,
        BTreeSet::from(["one".into()])
    );
}

/// A refused upload (the probe isn't "no data") changes nothing, and each
/// probe answer keeps its own kind.
#[tokio::test]
async fn upload_probe_answers_keep_their_kind() {
    let key = PlainClient::new("http://127.0.0.1:1");
    let cfg = |server: &str| SyncConfig {
        url: server.to_string(),
        ..key.config(false)
    };
    let d = device().await;
    add(&d, "one").await;
    let r = d.upload_to_server(cfg("http://127.0.0.1:1")).await;
    assert_eq!(kind(&r), "sync_unreachable", "{r:?}");
    let refused = http_server(|_| page("403 Forbidden", "text/plain", "no"));
    let r = d.upload_to_server(cfg(&refused)).await;
    assert_eq!(kind(&r), "sync_rejected", "{r:?}");
    let html = http_server(|_| page("200 OK", "text/html", "<html>hi</html>"));
    let r = d.upload_to_server(cfg(&html)).await;
    assert!(
        matches!(&r, Err(VelvetError::InvalidInput(m)) if m.contains("not a sync server")),
        "{r:?}"
    );
    assert_eq!(d.pending_upload().await.unwrap(), None);
    assert_eq!(titles(&d).len(), 1);
}

/// The pending upload survives a restart (SQLite engines keep it in a file
/// beside the database).
#[tokio::test]
async fn pending_upload_survives_reopening() {
    let Some((a, x, key, moved)) = two_servers().await else {
        return;
    };
    let proxy = fault_proxy(&x.url);
    let dir = tempfile::tempdir().unwrap();
    let open = || {
        Engine::open_sqlite(
            dir.path().to_path_buf(),
            EngineConfig { tz: chrono_tz::UTC },
        )
    };
    let d = open().await.unwrap();
    add(&d, "one").await;
    d.sync(cfg(&key, &a.url)).await.unwrap();
    proxy.fail("add-version", Fault::Refuse);
    assert!(d.upload_to_server(cfg(&moved, &proxy.url)).await.is_err());
    drop(d);
    // The engine thread closes the database shortly after the last handle.
    let d = loop {
        match open().await {
            Ok(d) => break d,
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
        }
    };
    assert_eq!(d.pending_upload().await.unwrap(), Some(proxy.url.clone()));
    let r = d.sync(cfg(&key, &a.url)).await;
    assert_eq!(kind(&r), "upload_pending", "{r:?}");
    proxy.heal();
    d.sync(cfg(&moved, &proxy.url)).await.unwrap();
    assert_eq!(d.pending_upload().await.unwrap(), None);
}
