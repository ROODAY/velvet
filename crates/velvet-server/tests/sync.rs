//! The sync protocol, served in-process, and the pushes it triggers.
//!
//! The protocol tests are ported from `taskchampion-sync-server` 0.7.1's
//! handler tests (`src/api/*.rs`,
//! https://github.com/GothenburgBitFactory/taskchampion-sync-server, MIT
//! license, (c) Dustin J. Mitchell and contributors), driven over HTTP
//! instead of seeding storage directly.

mod common;

use std::time::Duration;

use common::{
    Endpoint, SEGMENT, SNAPSHOT, TestServer, add_version, b64url_decode, post_raw, version_id,
};
use uuid::Uuid;
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::test_support::{PlainClient, today};
use velvet_core::views::list_view;
use velvet_core::{ListKey, NewTask};
use velvet_server::PUSH_BODY;
use velvet_server::testing::Receiver;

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
    let (url, client) = server.syncing().await;
    let parent = Uuid::new_v4();
    let resp = add_version(&url, client, parent).await;
    assert_eq!(resp.status(), 200);
    assert_ne!(version_id(&resp), parent);
    // No snapshot yet, so one is wanted urgently.
    assert_eq!(header(&resp, "x-snapshot-request"), Some("urgency=high"));
    assert_eq!(header(&resp, "x-parent-version-id"), None);
    assert_eq!(header(&resp, "cache-control"), NO_STORE);
}

/// A new device starts from the latest snapshot and fetches every version
/// after it one by one.
#[tokio::test(flavor = "multi_thread")]
async fn a_snapshot_is_asked_for_after_25_versions() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let mut parent = version_id(&add_version(&url, client, Uuid::nil()).await);
    assert_eq!(add_snapshot(&url, client, parent, b"s").await, 200);
    // `n` versions came between the snapshot and this one.
    for n in 0..=37 {
        let resp = add_version(&url, client, parent).await;
        let want = match n {
            0..25 => None,
            25..37 => Some("urgency=low"),
            _ => Some("urgency=high"),
        };
        assert_eq!(header(&resp, "x-snapshot-request"), want, "{n}");
        parent = version_id(&resp);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_creates_the_client_on_first_add() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    // Unknown client: get-child-version can't tell it from "no child yet".
    assert_eq!(child_of(&url, client, Uuid::nil()).await.status(), 404);
    // A new client's first version may name any parent.
    let parent = Uuid::new_v4();
    let resp = add_version(&url, client, parent).await;
    assert_eq!(resp.status(), 200);
    let v = version_id(&resp);
    // The client exists now, with that version as its latest.
    let got = child_of(&url, client, parent).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "x-version-id"), Some(v.to_string().as_str()));
    assert_eq!(child_of(&url, client, v).await.status(), 404);
    assert_eq!(add_version(&url, client, v).await.status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_conflict() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let v1 = version_id(&add_version(&url, client, Uuid::nil()).await);
    let resp = add_version(&url, client, Uuid::new_v4()).await;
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
    let (url, client) = server.syncing().await;
    let what = format!("add-version/{}", Uuid::nil());
    let bad = post_raw(&url, &what, client, "not/correct", "abcd").await;
    assert_eq!(bad.status(), 400);
    let none = reqwest::Client::new()
        .post(format!("{url}/v1/client/{what}"))
        .header("X-Client-Id", client.to_string())
        .body("abcd")
        .send()
        .await
        .unwrap();
    assert_eq!(none.status(), 400);
    // Nothing was stored.
    assert_eq!(child_of(&url, client, Uuid::nil()).await.status(), 404);
    // Parameters after the type are ignored, as upstream does.
    let with_params = format!("{SEGMENT}; charset=binary");
    let ok = post_raw(&url, &what, client, &with_params, "abcd").await;
    assert_eq!(ok.status(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_empty_body() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let what = format!("add-version/{}", Uuid::nil());
    let resp = post_raw(&url, &what, client, SEGMENT, "").await;
    assert_eq!(resp.status(), 400);
    assert_eq!(child_of(&url, client, Uuid::nil()).await.status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_version_over_100_mib_is_refused() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let what = format!("add-version/{}", Uuid::nil());
    let limit = 100 * 1024 * 1024;
    let resp = post_raw(&url, &what, client, SEGMENT, vec![b'x'; limit + 1]).await;
    assert_eq!(resp.status(), 400);
    // Exactly the limit is accepted.
    let resp = post_raw(&url, &what, client, SEGMENT, vec![b'x'; limit]).await;
    assert_eq!(resp.status(), 200);
}

// ---- get-child-version ----

#[tokio::test(flavor = "multi_thread")]
async fn get_child_version_found() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let parent = Uuid::new_v4();
    let body: &'static [u8] = b"\x00\x01segment bytes\xff";
    let added = post_raw(
        &url,
        &format!("add-version/{parent}"),
        client,
        SEGMENT,
        body,
    )
    .await;
    let v = version_id(&added);
    let got = child_of(&url, client, parent).await;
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
    let (url, client) = server.syncing().await;
    let v1 = version_id(&add_version(&url, client, Uuid::nil()).await);
    // The child of the nil version is the added version.
    let got = child_of(&url, client, Uuid::nil()).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "x-version-id"), Some(v1.to_string().as_str()));
    assert_eq!(
        header(&got, "x-parent-version-id"),
        Some(Uuid::nil().to_string().as_str())
    );
    // The child of an unknown parent is gone.
    let gone = child_of(&url, client, Uuid::new_v4()).await;
    assert_eq!(gone.status(), 410);
    assert_eq!(header(&gone, "x-version-id"), None);
    assert_eq!(header(&gone, "x-parent-version-id"), None);
    // The child of the latest version is not found (yet).
    let none = child_of(&url, client, v1).await;
    assert_eq!(none.status(), 404);
    assert_eq!(header(&none, "x-version-id"), None);
    assert_eq!(header(&none, "x-parent-version-id"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_child_version_unknown_client() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let resp = child_of(&url, client, Uuid::new_v4()).await;
    assert_eq!(resp.status(), 404);
    assert_eq!(header(&resp, "x-version-id"), None);
    assert_eq!(header(&resp, "x-parent-version-id"), None);
}

// ---- latest-version-id, and a history without its start ----

async fn latest(base: &str, client: Uuid) -> reqwest::Response {
    let url = format!("{base}/v1/client/latest-version-id");
    get(&url, client).send().await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn latest_version_id_tells_an_empty_account_from_nothing_new() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let none = latest(&url, client).await;
    assert_eq!(none.status(), 200);
    assert_eq!(version_id(&none), Uuid::nil());
    assert_eq!(header(&none, "cache-control"), NO_STORE);
    let v1 = version_id(&add_version(&url, client, Uuid::nil()).await);
    let v2 = version_id(&add_version(&url, client, v1).await);
    let got = latest(&url, client).await;
    assert_eq!((got.status().as_u16(), version_id(&got)), (200, v2));
}

/// Taskwarrior goes on from the version it had when the synced copy is gone.
/// It isn't refused, but until its snapshot is there this isn't the account.
#[tokio::test(flavor = "multi_thread")]
async fn a_history_without_its_start_is_incomplete_until_a_snapshot() {
    const FIRST: Uuid = Uuid::max();
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    assert_eq!(child_of(&url, client, FIRST).await.status(), 404);
    let start = Uuid::new_v4();
    let v1 = version_id(&add_version(&url, client, start).await);
    let v2 = version_id(&add_version(&url, client, v1).await);
    assert_eq!(latest(&url, client).await.status(), 410);
    assert_eq!(child_of(&url, client, Uuid::nil()).await.status(), 410);
    // The first version can be asked for, and says what it goes on from.
    let first = child_of(&url, client, FIRST).await;
    assert_eq!(first.status(), 200);
    assert_eq!(version_id(&first), v1);
    let parent = start.to_string();
    assert_eq!(header(&first, "x-parent-version-id"), Some(&*parent));
    assert_eq!(add_snapshot(&url, client, v2, b"s").await, 200);
    assert_eq!(version_id(&latest(&url, client).await), v2);
}

/// Where the start is there, nobody has to ask for it that way.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_version_of_a_whole_history_is_the_child_of_nil() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    add_version(&url, client, Uuid::nil()).await;
    assert_eq!(child_of(&url, client, Uuid::max()).await.status(), 410);
}

// ---- add-snapshot and snapshot ----

#[tokio::test(flavor = "multi_thread")]
async fn add_snapshot_then_snapshot_found() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let v1 = version_id(&add_version(&url, client, Uuid::nil()).await);
    assert_eq!(add_snapshot(&url, client, v1, b"abcd").await, 200);
    let got = snapshot(&url, client).await;
    assert_eq!(got.status(), 200);
    assert_eq!(header(&got, "content-type"), Some(SNAPSHOT));
    assert_eq!(header(&got, "x-version-id"), Some(v1.to_string().as_str()));
    assert_eq!(header(&got, "cache-control"), NO_STORE);
    assert_eq!(got.bytes().await.unwrap().as_ref(), b"abcd");
    // With a fresh snapshot, the next add-version asks for none.
    let next = add_version(&url, client, v1).await;
    assert_eq!(next.status(), 200);
    assert_eq!(header(&next, "x-snapshot-request"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_snapshot_bad_requests() {
    let server = TestServer::start(|_| {}).await;
    let (url, client) = server.syncing().await;
    let v1 = version_id(&add_version(&url, client, Uuid::nil()).await);
    let what = format!("add-snapshot/{v1}");
    let bad_type = post_raw(&url, &what, client, "not/correct", "abcd").await;
    assert_eq!(bad_type.status(), 400);
    let segment_type = post_raw(&url, &what, client, SEGMENT, "abcd").await;
    assert_eq!(segment_type.status(), 400);
    let empty = post_raw(&url, &what, client, SNAPSHOT, "").await;
    assert_eq!(empty.status(), 400);
    assert_eq!(snapshot(&url, client).await.status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn snapshot_none() {
    let server = TestServer::start(|_| {}).await;
    // An unknown client.
    let (unknown_url, unknown_client) = server.syncing().await;
    let unknown = snapshot(&unknown_url, unknown_client).await;
    assert_eq!(unknown.status(), 404);
    assert_eq!(header(&unknown, "cache-control"), NO_STORE);
    // A known client without a snapshot.
    let (url, client) = server.syncing().await;
    version_id(&add_version(&url, client, Uuid::nil()).await);
    assert_eq!(snapshot(&url, client).await.status(), 404);
    // A snapshot for a version that doesn't exist: 200, but not kept.
    assert_eq!(
        add_snapshot(&url, client, Uuid::new_v4(), b"abcd").await,
        200
    );
    assert_eq!(snapshot(&url, client).await.status(), 404);
    // A snapshot for an unknown client: 404.
    let (url, client) = server.syncing().await;
    assert_eq!(
        add_snapshot(&url, client, Uuid::new_v4(), b"abcd").await,
        404
    );
}

// ---- client id, index, prefix ----

#[tokio::test(flavor = "multi_thread")]
async fn missing_or_bad_client_id_is_a_400() {
    let server = TestServer::start(|_| {}).await;
    let http = reqwest::Client::new();
    let (base, _) = server.syncing().await;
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
    let expected = format!("Velvet server v{}", env!("CARGO_PKG_VERSION"));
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
    let (url, client) = server.syncing().await;
    let session = url.strip_prefix(&server.base).unwrap();
    let http = reqwest::Client::new();
    // Outside the prefix: 404.
    for base in [format!("{root}{session}"), format!("{root}/syncx{session}")] {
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
    let added = add_version(&url, client, Uuid::nil()).await;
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
            clients.push(server.syncing().await);
        }
        let burst = clients.into_iter().enumerate().map(|(i, (base, client))| {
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
        nag: None,
        priority: None,
        tags: vec![],
    }
}

async fn engine() -> Engine {
    Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap()
}

fn titles(e: &Engine) -> Vec<String> {
    let mut titles: Vec<String> = list_view(
        &e.snapshot(),
        &ListKey::MyTasks,
        today(),
        velvet_core::test_support::now(),
    )
    .unwrap()
    .open
    .iter()
    .map(|n| n.task.title.clone())
    .collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn two_velvet_devices_sync_through_the_server() {
    let server = TestServer::start(|c| c.prefix = "/sync".into()).await;
    let (url, client_id) = server.syncing().await;
    let account = PlainClient {
        client_id,
        ..PlainClient::new(&url)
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
    let (_, devices) = sessions(&server, client, 3).await;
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
    for name in ["ok-b", "ok-c"] {
        ep.wait_for(name, 1).await;
    }
    tokio::time::sleep(SETTLE).await;
    for name in ["ok-b", "ok-c"] {
        assert_eq!(ep.count(name), 1, "{name}");
        // Encrypted: the header, a record and its tag, not the plain body.
        assert!(ep.hits(name)[0].body.len() > 86 + PUSH_BODY.len());
    }
    assert_eq!(ep.count("ok-a"), 0);

    // Another account's upload pushes none of these devices.
    let (url, other_client) = server.syncing().await;
    let resp = add_version(&url, other_client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(
        names.map(|name| ep.count(name)),
        [0, 1, 1],
        "the sender isn't pushed"
    );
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
    // Long enough for three uploads on a busy machine.
    let window = Duration::from_secs(2);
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

#[tokio::test(flavor = "multi_thread")]
async fn registration_requires_push_keys() {
    let server = TestServer::start(|_| {}).await;
    let (_, devices) = sessions(&server, Uuid::new_v4(), 1).await;
    let token = &devices[0].1;
    let url = "https://push.example.com/up";
    let good = Receiver::new();
    let (p, a) = (good.p256dh(), good.auth());
    // The key is 65 bytes starting 0x04, the auth 16 bytes; all base64url.
    let short_auth = "AAAA";
    let not_a_point = "A".repeat(87);
    let padded = format!("{p}=");
    for keys in [
        None,
        Some((p.as_str(), short_auth)),
        Some((not_a_point.as_str(), a.as_str())),
        Some((a.as_str(), p.as_str())),
        Some((padded.as_str(), a.as_str())),
        Some(("", "")),
    ] {
        assert_eq!(
            server.register_keys(token, url, keys).await,
            400,
            "{keys:?}"
        );
    }
    // One of the two missing.
    let http = reqwest::Client::new();
    let body = serde_json::json!({"transport": "unifiedpush", "endpoint": url, "p256dh": p});
    let resp = http
        .post(format!("{}/push/register", server.base))
        .bearer_auth(token)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    assert_eq!(
        resp.text().await.unwrap(),
        "p256dh and auth must be the push keys"
    );
    assert_eq!(server.register_for(token, url, &good).await, 204);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_pushes_encrypted() {
    let server = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (_, devices) = sessions(&server, client, 2).await;
    let receiver = Receiver::new();
    assert_eq!(
        server
            .register_for(&devices[1].1, &ep.url("ok-b"), &receiver)
            .await,
        204
    );
    let resp = add_version(&server.s(&devices[0].1), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    ep.wait_for("ok-b", 1).await;
    let hit = &ep.hits("ok-b")[0];

    assert_eq!(hit.header("content-encoding"), "aes128gcm");
    assert_eq!(hit.header("ttl"), "3600");
    assert_eq!(hit.header("urgency"), "high");

    // `vapid t=<jwt>, k=<key>`: k is the key `info` publishes; aud is the
    // endpoint's origin; sub the web app.
    let info = reqwest::get(format!("{}/account/api/info", server.base))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let info: serde_json::Value = serde_json::from_str(&info).unwrap();
    let auth = hit.header("authorization");
    let rest = auth.strip_prefix("vapid t=").expect(auth);
    let (jwt, k) = rest.split_once(", k=").expect(auth);
    assert_eq!(k, info["vapid_public_key"].as_str().unwrap());
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let claims: serde_json::Value = serde_json::from_slice(&b64url_decode(parts[1])).unwrap();
    assert_eq!(claims["aud"], ep.base.as_str());
    assert_eq!(claims["sub"], common::WEB_URL);
    let exp = claims["exp"].as_i64().unwrap();
    let now = common::now_ms() / 1000;
    assert!(
        (now + 11 * 3600..=now + 12 * 3600 + 5).contains(&exp),
        "{exp}"
    );

    assert_eq!(hit.decrypt(receiver), PUSH_BODY.as_bytes());
}
