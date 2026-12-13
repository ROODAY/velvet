//! The sync protocol, served in-process, and the pushes it triggers.
//!
//! The protocol tests are ported from `taskchampion-sync-server` 0.7.1's
//! handler tests (`src/api/*.rs`,
//! https://github.com/GothenburgBitFactory/taskchampion-sync-server, MIT
//! license, (c) Dustin J. Mitchell and contributors), driven over HTTP
//! instead of seeding storage directly.

mod common;

use std::time::Duration;

use common::{Endpoint, SEGMENT, SNAPSHOT, TestServer, add_version, post_raw, version_id};
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::test_support::{PlainClient, today};
use prio_core::views::list_view;
use prio_core::{ListKey, NewTask};
use prio_server::PUSH_BODY;
use uuid::Uuid;

/// Longer than the tests' 300 ms coalescing window.
const SETTLE: Duration = Duration::from_millis(600);

async fn status_of(req: reqwest::RequestBuilder) -> u16 {
    req.send().await.unwrap().status().as_u16()
}

fn get(url: &str, client: Uuid) -> reqwest::RequestBuilder {
    reqwest::Client::new()
        .get(url)
        .header("X-Client-Id", client.to_string())
}

async fn child_of(base: &str, client: Uuid, parent: Uuid) -> reqwest::Response {
    get(
        &format!("{base}/v1/client/get-child-version/{parent}"),
        client,
    )
    .send()
    .await
    .unwrap()
}

async fn snapshot(base: &str, client: Uuid) -> reqwest::Response {
    get(&format!("{base}/v1/client/snapshot"), client)
        .send()
        .await
        .unwrap()
}

async fn add_snapshot(base: &str, client: Uuid, version: Uuid, body: &'static [u8]) -> u16 {
    post_raw(
        base,
        &format!("add-snapshot/{version}"),
        client,
        SNAPSHOT,
        body,
    )
    .await
    .status()
    .as_u16()
}

fn header<'a>(resp: &'a reqwest::Response, name: &str) -> Option<&'a str> {
    resp.headers().get(name).map(|v| v.to_str().unwrap())
}

const NO_STORE: Option<&str> = Some("no-store, max-age=0");

// ---- add-version ----

#[tokio::test(flavor = "multi_thread")]
async fn add_version_success() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let parent = Uuid::new_v4();
    let resp = add_version(&server.base, client, parent).await;
    assert_eq!(resp.status(), 200);
    assert_ne!(version_id(&resp), parent);
    // No snapshot yet, so one is wanted urgently.
    assert_eq!(header(&resp, "x-snapshot-request"), Some("urgency=high"));
    assert_eq!(header(&resp, "x-parent-version-id"), None);
    assert_eq!(header(&resp, "cache-control"), NO_STORE);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_creates_the_client_on_first_add() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    // Unknown client: get-child-version can't tell it from "no child yet".
    assert_eq!(
        child_of(&server.base, client, Uuid::nil()).await.status(),
        404
    );
    // A new client's first version may name any parent.
    let parent = Uuid::new_v4();
    let resp = add_version(&server.base, client, parent).await;
    assert_eq!(resp.status(), 200);
    let v = version_id(&resp);
    // The client exists now, with that version as its latest.
    let got = child_of(&server.base, client, parent).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "x-version-id"), Some(v.to_string().as_str()));
    assert_eq!(child_of(&server.base, client, v).await.status(), 404);
    assert_eq!(add_version(&server.base, client, v).await.status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_conflict() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let v1 = version_id(&add_version(&server.base, client, Uuid::nil()).await);
    let resp = add_version(&server.base, client, Uuid::new_v4()).await;
    assert_eq!(resp.status(), 409);
    assert_eq!(header(&resp, "x-version-id"), None);
    assert_eq!(
        header(&resp, "x-parent-version-id"),
        Some(v1.to_string().as_str())
    );
    assert_eq!(header(&resp, "cache-control"), NO_STORE);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_wrong_content_type() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let what = format!("add-version/{}", Uuid::nil());
    let bad = post_raw(&server.base, &what, client, "not/correct", "abcd").await;
    assert_eq!(bad.status(), 400);
    let none = reqwest::Client::new()
        .post(format!("{}/v1/client/{what}", server.base))
        .header("X-Client-Id", client.to_string())
        .body("abcd")
        .send()
        .await
        .unwrap();
    assert_eq!(none.status(), 400);
    // Nothing was stored.
    assert_eq!(
        child_of(&server.base, client, Uuid::nil()).await.status(),
        404
    );
    // Parameters after the type are ignored, as upstream does.
    let with_params = format!("{SEGMENT}; charset=binary");
    let ok = post_raw(&server.base, &what, client, &with_params, "abcd").await;
    assert_eq!(ok.status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_empty_body() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let what = format!("add-version/{}", Uuid::nil());
    let resp = post_raw(&server.base, &what, client, SEGMENT, "").await;
    assert_eq!(resp.status(), 400);
    assert_eq!(
        child_of(&server.base, client, Uuid::nil()).await.status(),
        404
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_over_100_mib_is_refused() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let what = format!("add-version/{}", Uuid::nil());
    let limit = 100 * 1024 * 1024;
    let resp = post_raw(&server.base, &what, client, SEGMENT, vec![b'x'; limit + 1]).await;
    assert_eq!(resp.status(), 400);
    // Exactly the limit is accepted.
    let resp = post_raw(&server.base, &what, client, SEGMENT, vec![b'x'; limit]).await;
    assert_eq!(resp.status(), 200);
}

// ---- get-child-version ----

#[tokio::test(flavor = "multi_thread")]
async fn get_child_version_found() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let parent = Uuid::new_v4();
    let body: &'static [u8] = b"\x00\x01segment bytes\xff";
    let added = post_raw(
        &server.base,
        &format!("add-version/{parent}"),
        client,
        SEGMENT,
        body,
    )
    .await;
    let v = version_id(&added);
    let got = child_of(&server.base, client, parent).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "content-type"), Some(SEGMENT));
    assert_eq!(header(&got, "x-version-id"), Some(v.to_string().as_str()));
    assert_eq!(
        header(&got, "x-parent-version-id"),
        Some(parent.to_string().as_str())
    );
    assert_eq!(header(&got, "cache-control"), NO_STORE);
    assert_eq!(got.bytes().await.unwrap().as_ref(), body);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_child_version_not_found_and_gone() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let v1 = version_id(&add_version(&server.base, client, Uuid::nil()).await);
    // The child of the nil version is the added version.
    let got = child_of(&server.base, client, Uuid::nil()).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "x-version-id"), Some(v1.to_string().as_str()));
    assert_eq!(
        header(&got, "x-parent-version-id"),
        Some(Uuid::nil().to_string().as_str())
    );
    // The child of an unknown parent is gone.
    let gone = child_of(&server.base, client, Uuid::new_v4()).await;
    assert_eq!(gone.status(), 410);
    assert_eq!(header(&gone, "x-version-id"), None);
    assert_eq!(header(&gone, "x-parent-version-id"), None);
    // The child of the latest version is not found (yet).
    let none = child_of(&server.base, client, v1).await;
    assert_eq!(none.status(), 404);
    assert_eq!(header(&none, "x-version-id"), None);
    assert_eq!(header(&none, "x-parent-version-id"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_child_version_unknown_client() {
    let server = TestServer::start(|_| {}).await;
    let resp = child_of(&server.base, server.taskwarrior().await, Uuid::new_v4()).await;
    assert_eq!(resp.status(), 404);
    assert_eq!(header(&resp, "x-version-id"), None);
    assert_eq!(header(&resp, "x-parent-version-id"), None);
}

// ---- add-snapshot and snapshot ----

#[tokio::test(flavor = "multi_thread")]
async fn add_snapshot_then_snapshot_found() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let v1 = version_id(&add_version(&server.base, client, Uuid::nil()).await);
    assert_eq!(add_snapshot(&server.base, client, v1, b"abcd").await, 200);
    let got = snapshot(&server.base, client).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "content-type"), Some(SNAPSHOT));
    assert_eq!(header(&got, "x-version-id"), Some(v1.to_string().as_str()));
    assert_eq!(header(&got, "cache-control"), NO_STORE);
    assert_eq!(got.bytes().await.unwrap().as_ref(), b"abcd");
    // With a fresh snapshot, the next add-version asks for none.
    let next = add_version(&server.base, client, v1).await;
    assert_eq!(next.status(), 200);
    assert_eq!(header(&next, "x-snapshot-request"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_snapshot_bad_requests() {
    let server = TestServer::start(|_| {}).await;
    let client = server.taskwarrior().await;
    let v1 = version_id(&add_version(&server.base, client, Uuid::nil()).await);
    let what = format!("add-snapshot/{v1}");
    let bad_type = post_raw(&server.base, &what, client, "not/correct", "abcd").await;
    assert_eq!(bad_type.status(), 400);
    let segment_type = post_raw(&server.base, &what, client, SEGMENT, "abcd").await;
    assert_eq!(segment_type.status(), 400);
    let empty = post_raw(&server.base, &what, client, SNAPSHOT, "").await;
    assert_eq!(empty.status(), 400);
    assert_eq!(snapshot(&server.base, client).await.status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn snapshot_none() {
    let server = TestServer::start(|_| {}).await;
    // An unknown client.
    let unknown = snapshot(&server.base, server.taskwarrior().await).await;
    assert_eq!(unknown.status(), 404);
    assert_eq!(header(&unknown, "cache-control"), NO_STORE);
    // A known client without a snapshot.
    let client = server.taskwarrior().await;
    version_id(&add_version(&server.base, client, Uuid::nil()).await);
    assert_eq!(snapshot(&server.base, client).await.status(), 404);
    // A snapshot for a version that doesn't exist: 200, but not kept.
    assert_eq!(
        add_snapshot(&server.base, client, Uuid::new_v4(), b"abcd").await,
        200
    );
    assert_eq!(snapshot(&server.base, client).await.status(), 404);
    // A snapshot for an unknown client: 404.
    assert_eq!(
        add_snapshot(
            &server.base,
            server.taskwarrior().await,
            Uuid::new_v4(),
            b"abcd"
        )
        .await,
        404
    );
}

// ---- client id, index, prefix ----

#[tokio::test(flavor = "multi_thread")]
async fn missing_or_bad_client_id_is_a_400() {
    let server = TestServer::start(|_| {}).await;
    let http = reqwest::Client::new();
    let base = &server.base;
    let v = Uuid::new_v4();
    for id in [None, Some("not-a-uuid"), Some("")] {
        let requests = [
            http.post(format!("{base}/v1/client/add-version/{v}"))
                .header("Content-Type", SEGMENT)
                .body("abcd"),
            http.get(format!("{base}/v1/client/get-child-version/{v}")),
            http.post(format!("{base}/v1/client/add-snapshot/{v}"))
                .header("Content-Type", SNAPSHOT)
                .body("abcd"),
            http.get(format!("{base}/v1/client/snapshot")),
        ];
        for req in requests {
            let req = match id {
                Some(id) => req.header("X-Client-Id", id),
                None => req,
            };
            let resp = req.send().await.unwrap();
            assert_eq!(resp.status(), 400, "client id {id:?}");
            assert_eq!(header(&resp, "cache-control"), NO_STORE);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_index_names_the_server() {
    let expected = format!("Prio server v{}", env!("CARGO_PKG_VERSION"));
    let plain = TestServer::start(|_| {}).await;
    let resp = reqwest::get(format!("{}/", plain.base)).await.unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(header(&resp, "cache-control"), NO_STORE);
    assert_eq!(resp.text().await.unwrap(), expected);

    let prefixed = TestServer::start(|c| c.prefix = "/sync".into()).await;
    for url in [format!("{}/", prefixed.base), prefixed.base.clone()] {
        let resp = reqwest::get(&url).await.unwrap();
        assert_eq!(resp.status(), 200, "{url}");
        assert_eq!(resp.text().await.unwrap(), expected);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_prefix_is_enforced() {
    let server = TestServer::start(|c| c.prefix = "/sync".into()).await;
    let root = server.base.trim_end_matches("/sync").to_string();
    let client = server.taskwarrior().await;
    let http = reqwest::Client::new();
    // Outside the prefix: 404.
    for base in [root.clone(), format!("{root}/syncx")] {
        let added = add_version(&base, client, Uuid::nil()).await;
        assert_eq!(added.status(), 404, "{base}");
        let snap = get(&format!("{base}/v1/client/snapshot"), client);
        assert_eq!(status_of(snap).await, 404, "{base}");
    }
    assert_eq!(
        status_of(http.post(format!("{root}/push/register"))).await,
        404
    );
    assert_eq!(status_of(http.get(format!("{root}/"))).await, 404);
    // Under it: served.
    let added = add_version(&server.base, client, Uuid::nil()).await;
    assert_eq!(added.status(), 200);
    // `/healthz` is at the root only.
    let health = http.get(format!("{root}/healthz")).send().await.unwrap();
    assert_eq!(health.status(), 200);
    assert_eq!(health.text().await.unwrap(), "ok");
    assert_eq!(
        status_of(http.get(format!("{}/healthz", server.base))).await,
        404
    );
}

// ---- load ----

/// More concurrent sync requests than the runtime has blocking threads all
/// complete: a sync call must never wait on a blocking task queued behind it.
#[test]
fn a_burst_beyond_the_blocking_pool_completes() {
    const BLOCKING_THREADS: usize = 4;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(BLOCKING_THREADS)
        .enable_all()
        .build()
        .unwrap();
    let done = rt.block_on(async {
        let server = TestServer::start(|_| {}).await;
        let mut clients = Vec::new();
        for _ in 0..BLOCKING_THREADS * 8 {
            clients.push(server.taskwarrior().await);
        }
        let burst = clients.into_iter().enumerate().map(|(i, client)| {
            let base = server.base.clone();
            tokio::spawn(async move {
                let status = if i % 2 == 0 {
                    add_version(&base, client, Uuid::nil()).await.status()
                } else {
                    snapshot(&base, client).await.status()
                };
                (i, status.as_u16())
            })
        });
        let all = join_all(burst.collect());
        tokio::time::timeout(Duration::from_secs(30), all).await
    });
    // A deadlocked runtime would hang on drop; don't wait for it.
    rt.shutdown_timeout(Duration::from_secs(1));
    let results = done.expect("the burst deadlocked");
    for (i, status) in results {
        assert_eq!(status, if i % 2 == 0 { 200 } else { 404 }, "request {i}");
    }
}

async fn join_all(handles: Vec<tokio::task::JoinHandle<(usize, u16)>>) -> Vec<(usize, u16)> {
    let mut out = Vec::new();
    for h in handles {
        out.push(h.await.unwrap());
    }
    out
}

// ---- real syncs ----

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
    }
}

async fn engine() -> Engine {
    Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap()
}

fn titles(e: &Engine) -> Vec<String> {
    let mut titles: Vec<String> = list_view(&e.snapshot(), &ListKey::MyTasks, today())
        .unwrap()
        .open
        .iter()
        .map(|n| n.task.title.clone())
        .collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn two_prio_devices_sync_through_the_server() {
    let server = TestServer::start(|c| c.prefix = "/sync".into()).await;
    // Through the plain route, as an account's Taskwarrior syncs.
    let account = PlainClient {
        client_id: server.taskwarrior().await,
        ..PlainClient::new(&server.base)
    };
    let (a, b) = (engine().await, engine().await);

    a.exec(Command::AddTask(new_task("from a"))).await.unwrap();
    a.sync(account.config(false)).await.unwrap();
    b.sync(account.config(false)).await.unwrap();
    assert_eq!(titles(&b), ["from a"]);

    b.exec(Command::AddTask(new_task("from b"))).await.unwrap();
    b.sync(account.config(false)).await.unwrap();
    a.sync(account.config(false)).await.unwrap();
    assert_eq!(titles(&a), ["from a", "from b"]);
}

// ---- pushes ----

/// An account (its client id `client`) with `n` device sessions; tokens in
/// order.
async fn sessions(server: &TestServer, client: Uuid, n: usize) -> (i64, Vec<(i64, String)>) {
    let account = server.account(client).await;
    let mut out = Vec::new();
    for _ in 0..n {
        let (session, token) = server.session(&account).await;
        out.push((session.id, token));
    }
    (account.id, out)
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_pushes_others_not_the_sender() {
    let server = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (account, devices) = sessions(&server, client, 3).await;
    let names = ["ok-a", "ok-b", "ok-c"];
    for ((_, token), name) in devices.iter().zip(names) {
        assert_eq!(server.register(token, &ep.url(name)).await, 204);
    }
    // Another account's device must not hear about it.
    let (_, other) = sessions(&server, Uuid::new_v4(), 1).await;
    assert_eq!(server.register(&other[0].1, &ep.url("ok-other")).await, 204);

    // Through A's session: B and C are pushed, A isn't.
    let resp = add_version(&server.s(&devices[0].1), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    let v1 = version_id(&resp);
    for name in ["ok-b", "ok-c"] {
        ep.wait_for(name, 1).await;
    }
    tokio::time::sleep(SETTLE).await;
    for name in ["ok-b", "ok-c"] {
        assert_eq!(ep.count(name), 1, "{name}");
        assert_eq!(ep.hits(name)[0].body, PUSH_BODY.as_bytes());
    }
    assert_eq!(ep.count("ok-a"), 0);

    // The plain route (Taskwarrior) has no sender: every device is pushed.
    server
        .db
        .set_allow_taskwarrior(account, true)
        .await
        .unwrap();
    let resp = add_version(&server.base, client, v1).await;
    assert_eq!(resp.status(), 200);
    ep.wait_for("ok-a", 1).await;
    for name in ["ok-b", "ok-c"] {
        ep.wait_for(name, 2).await;
    }
    // Another account's Taskwarrior upload pushes none of these devices.
    let resp = add_version(&server.base, server.taskwarrior().await, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-a"), 1);
    assert_eq!(ep.count("ok-other"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicts_and_snapshots_do_not_push() {
    let server = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (_, devices) = sessions(&server, client, 2).await;
    server.register(&devices[1].1, &ep.url("ok-other")).await;
    let base = server.s(&devices[0].1);

    let first = add_version(&base, client, Uuid::nil()).await;
    assert_eq!(first.status(), 200);
    let v1 = version_id(&first);
    ep.wait_for("ok-other", 1).await;
    tokio::time::sleep(SETTLE).await;

    // A stale parent: 409.
    let conflict = add_version(&base, client, Uuid::nil()).await;
    assert_eq!(conflict.status(), 409);
    // A snapshot adds no data.
    assert_eq!(
        add_snapshot(&base, client, v1, b"opaque snapshot").await,
        200
    );
    // A failed upload (bad content type: 400) doesn't push either.
    let what = format!("add-version/{v1}");
    let bad = post_raw(&base, &what, client, "text/plain", "x").await;
    assert_eq!(bad.status(), 400);

    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-other"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn pushes_coalesce_within_the_window() {
    let window = Duration::from_millis(500);
    let server = TestServer::start(|c| c.coalesce = window).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (_, devices) = sessions(&server, client, 2).await;
    server.register(&devices[1].1, &ep.url("ok-b")).await;
    let base = server.s(&devices[0].1);

    // Three uploads in quick succession: one push now, one merged push when
    // the window ends.
    let mut parent = Uuid::nil();
    for _ in 0..3 {
        let resp = add_version(&base, client, parent).await;
        assert_eq!(resp.status(), 200);
        parent = version_id(&resp);
    }
    ep.wait_for("ok-b", 2).await;
    tokio::time::sleep(window * 2).await;
    let hits = ep.hits("ok-b");
    assert_eq!(hits.len(), 2, "three uploads, two pushes");
    let gap = hits[1].at - hits[0].at;
    assert!(gap >= window - Duration::from_millis(50), "gap {gap:?}");

    // After a quiet window the next upload pushes at once.
    let before = std::time::Instant::now();
    assert_eq!(add_version(&base, client, parent).await.status(), 200);
    ep.wait_for("ok-b", 3).await;
    assert!(before.elapsed() < window, "took {:?}", before.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn gone_endpoints_drop_the_registration() {
    let server = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (account, devices) = sessions(&server, client, 4).await;
    for ((_, token), name) in devices.iter().zip(["gone-1", "missing-1", "ok-1"]) {
        server.register(token, &ep.url(name)).await;
    }
    let sender = server.s(&devices[3].1);

    assert_eq!(
        add_version(&sender, client, Uuid::nil()).await.status(),
        200
    );
    ep.wait_for("gone-1", 1).await;
    ep.wait_for("missing-1", 1).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(server.registered(account).await, vec![devices[2].0]);
    // No retries after a 404 or 410.
    assert_eq!(ep.count("gone-1"), 1);
    assert_eq!(ep.count("missing-1"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn failing_endpoints_are_retried_three_times_then_dropped() {
    let server = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (account, devices) = sessions(&server, client, 2).await;
    server.register(&devices[1].1, &ep.url("fail-1")).await;

    let sender = server.s(&devices[0].1);
    assert_eq!(
        add_version(&sender, client, Uuid::nil()).await.status(),
        200
    );
    ep.wait_for("fail-1", 3).await;
    tokio::time::sleep(SETTLE).await;
    let hits = ep.hits("fail-1");
    assert_eq!(hits.len(), 3);
    // Backoff 50 ms, then 100 ms.
    assert!(hits[1].at - hits[0].at >= Duration::from_millis(45));
    assert!(hits[2].at - hits[1].at >= Duration::from_millis(95));
    // The registration stays: only 404 and 410 remove it.
    assert_eq!(server.registered(account).await, vec![devices[1].0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_most_twenty_devices_the_oldest_is_dropped() {
    let server = TestServer::start(|_| {}).await;
    let (account, devices) = sessions(&server, Uuid::new_v4(), 21).await;
    let up = "https://push.example.com/up";
    for (_, token) in &devices[..20] {
        assert_eq!(server.register(token, up).await, 204);
    }
    // Re-registering the first makes the second the oldest.
    server.register(&devices[0].1, up).await;
    server.register(&devices[20].1, up).await;
    let now = server.registered(account).await;
    assert_eq!(now.len(), 20);
    assert!(!now.contains(&devices[1].0));
    assert!(now.contains(&devices[0].0));
    assert!(now.contains(&devices[20].0));
}

#[tokio::test(flavor = "multi_thread")]
async fn register_validates_its_input() {
    let server = TestServer::start(|c| c.allow_http_endpoints = false).await;
    let (account, devices) = sessions(&server, Uuid::new_v4(), 1).await;
    let (id, token) = devices[0].clone();
    let http = reqwest::Client::new();
    let reg = |body: String| {
        http.post(format!("{}/push/register", server.base))
            .bearer_auth(&token)
            .header("Content-Type", "application/json")
            .body(body)
    };
    let json = |transport: &str, endpoint: &str| {
        serde_json::json!({ "transport": transport, "endpoint": endpoint }).to_string()
    };

    // https only, unless ALLOW_HTTP_ENDPOINTS.
    assert_eq!(
        server.register(&token, "http://push.example.com/up").await,
        400
    );
    assert_eq!(
        server.register(&token, "https://push.example.com/up").await,
        204
    );
    // Bodies over 4 KiB.
    let long = format!("https://push.example.com/{}", "a".repeat(4096));
    assert_eq!(status_of(reg(json("unifiedpush", &long))).await, 413);
    // Other bad input.
    assert_eq!(
        status_of(reg(json("fcm", "https://push.example.com/up"))).await,
        400
    );
    assert_eq!(status_of(reg(json("unifiedpush", "not a url"))).await, 400);
    assert_eq!(status_of(reg("{".into())).await, 400);
    assert_eq!(
        status_of(reg(r#"{"transport":"unifiedpush"}"#.into())).await,
        400
    );
    // No session, or an unknown one.
    let anonymous = http
        .post(format!("{}/push/register", server.base))
        .body(json("unifiedpush", "https://push.example.com/up"));
    assert_eq!(status_of(anonymous).await, 401);
    assert_eq!(
        server.register("nope", "https://push.example.com/up").await,
        401
    );
    let get = http.get(format!("{}/push/register", server.base));
    assert_eq!(status_of(get).await, 405);
    assert_eq!(server.registered(account).await, vec![id]);
}

#[tokio::test(flavor = "multi_thread")]
async fn unregister_removes_the_registration() {
    let server = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (account, devices) = sessions(&server, client, 2).await;
    let token = &devices[1].1;
    server.register(token, &ep.url("ok-1")).await;
    let del = reqwest::Client::new()
        .delete(format!("{}/push/register", server.base))
        .bearer_auth(token);
    assert_eq!(status_of(del).await, 204);
    assert!(server.registered(account).await.is_empty());

    let sender = server.s(&devices[0].1);
    assert_eq!(
        add_version(&sender, client, Uuid::nil()).await.status(),
        200
    );
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-1"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn endpoint_hosts_limit_registration() {
    let server = TestServer::start(|c| {
        c.allow_http_endpoints = false;
        c.endpoint_hosts = Some(vec!["ntfy.example.com".into(), ".push.example.org".into()]);
    })
    .await;
    let (account, devices) = sessions(&server, Uuid::new_v4(), 4).await;
    let endpoints = [
        ("https://NTFY.example.com/up", 204),
        ("https://eu.push.example.org/up", 204),
        ("https://other.example.com/up", 400),
        ("https://push.example.org/up", 400),
    ];
    for ((_, token), (endpoint, status)) in devices.iter().zip(endpoints) {
        assert_eq!(server.register(token, endpoint).await, status, "{endpoint}");
    }
    assert_eq!(server.registered(account).await.len(), 2);
}
