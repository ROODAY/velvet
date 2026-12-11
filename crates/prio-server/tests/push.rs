//! prio-server in front of a real taskchampion-sync-server, with a fake
//! UnifiedPush endpoint. Skipped locally when `PRIO_SYNC_URL` is unset.

mod common;

use std::time::Duration;

use common::{
    AllowListServer, Endpoint, Push, SEGMENT, SNAPSHOT, add_version, post_raw, version_id,
};
use prio_core::sync::{ServerUrl, SyncKey};
use prio_core::test_support::{mem_store, sync_url, today};
use prio_core::views::list_view;
use prio_core::{ListKey, NewTask};
use prio_server::PUSH_BODY;
use uuid::Uuid;

const TZ: chrono_tz::Tz = chrono_tz::UTC;

/// Longer than the tests' 300 ms coalescing window.
const SETTLE: Duration = Duration::from_millis(600);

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

async fn status_of(req: reqwest::RequestBuilder) -> u16 {
    req.send().await.unwrap().status().as_u16()
}

#[tokio::test(flavor = "multi_thread")]
async fn real_syncs_go_through_and_push_the_other_device() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |c| c.prefix = "/sync".into()).await;
    let ep = Endpoint::start().await;
    let key = SyncKey::generate(&push.base);
    let (da, db) = (Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(push.register(key.client_id, da, &ep.url("ok-a")).await, 204);
    assert_eq!(push.register(key.client_id, db, &ep.url("ok-b")).await, 204);

    let server = ServerUrl::parse(&key.url).unwrap();
    let mut cfg_a = key.config(&server, false);
    cfg_a.url = push.device_url(da);
    let mut cfg_b = key.config(&server, false);
    cfg_b.url = push.device_url(db);
    let mut a = mem_store(TZ).await;
    let mut b = mem_store(TZ).await;

    a.add_task(new_task("from a")).await.unwrap();
    a.sync(&cfg_a).await.unwrap();
    ep.wait_for("ok-b", 1).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-a"), 0, "the sender is not pushed");
    assert_eq!(ep.hits("ok-b")[0].body, PUSH_BODY.as_bytes());

    b.sync(&cfg_b).await.unwrap();
    b.add_task(new_task("from b")).await.unwrap();
    b.sync(&cfg_b).await.unwrap();
    ep.wait_for("ok-a", 1).await;
    a.sync(&cfg_a).await.unwrap();

    for store in [&a, &b] {
        let mut titles: Vec<String> = list_view(store.index(), &ListKey::MyTasks, today())
            .unwrap()
            .open
            .iter()
            .map(|n| n.task.title.clone())
            .collect();
        titles.sort();
        assert_eq!(titles, ["from a", "from b"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_pushes_others_not_the_sender() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let devices = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    for (d, name) in devices.iter().zip(["ok-a", "ok-b", "ok-c"]) {
        assert_eq!(push.register(client, *d, &ep.url(name)).await, 204);
    }
    // Another account's device must not hear about it.
    assert_eq!(
        push.register(Uuid::new_v4(), Uuid::new_v4(), &ep.url("ok-other"))
            .await,
        204
    );

    let resp = add_version(&push.device_url(devices[0]), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    assert!(resp.headers().contains_key("x-version-id"));
    ep.wait_for("ok-b", 1).await;
    ep.wait_for("ok-c", 1).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-a"), 0);
    assert_eq!(ep.count("ok-b"), 1);
    assert_eq!(ep.count("ok-c"), 1);
    assert_eq!(ep.count("ok-other"), 0);
    for h in ep.hits("ok-b").iter().chain(&ep.hits("ok-c")) {
        assert_eq!(h.body, PUSH_BODY.as_bytes());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_through_the_plain_url_pushes_every_device() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    push.register(client, Uuid::new_v4(), &ep.url("ok-a")).await;
    push.register(client, Uuid::new_v4(), &ep.url("ok-b")).await;

    let resp = add_version(&push.base, client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    ep.wait_for("ok-a", 1).await;
    ep.wait_for("ok-b", 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicts_and_snapshots_do_not_push() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (sender, other) = (Uuid::new_v4(), Uuid::new_v4());
    push.register(client, other, &ep.url("ok-other")).await;
    let dev_url = push.device_url(sender);

    let first = add_version(&dev_url, client, Uuid::nil()).await;
    assert_eq!(first.status(), 200);
    let v1 = version_id(&first);
    ep.wait_for("ok-other", 1).await;
    tokio::time::sleep(SETTLE).await;

    // A stale parent: 409, with the expected parent passed through.
    let conflict = add_version(&dev_url, client, Uuid::nil()).await;
    assert_eq!(conflict.status(), 409);
    assert_eq!(
        conflict.headers()["x-parent-version-id"].to_str().unwrap(),
        v1.to_string()
    );
    // A snapshot adds no data.
    let snap = post_raw(
        &dev_url,
        &format!("add-snapshot/{v1}"),
        client,
        SNAPSHOT,
        b"opaque snapshot",
    )
    .await;
    assert_eq!(snap.status(), 200);
    // A failed upload (bad content type: 400) doesn't push either.
    let bad = post_raw(
        &dev_url,
        &format!("add-version/{v1}"),
        client,
        "text/plain",
        b"x",
    )
    .await;
    assert_eq!(bad.status(), 400);

    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-other"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn bodies_and_protocol_headers_pass_through_both_ways() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |c| c.prefix = "/sync".into()).await;
    let client = Uuid::new_v4();
    let dev_url = push.device_url(Uuid::new_v4());
    let http = reqwest::Client::new();

    // Nothing yet: 404 passes through.
    let child = |parent: Uuid| {
        http.get(format!("{dev_url}/v1/client/get-child-version/{parent}"))
            .header("X-Client-Id", client.to_string())
    };
    assert_eq!(status_of(child(Uuid::nil())).await, 404);

    let body: &'static [u8] = b"\x00\x01segment bytes\xff";
    let added = post_raw(
        &dev_url,
        "add-version/00000000-0000-0000-0000-000000000000",
        client,
        SEGMENT,
        body,
    )
    .await;
    assert_eq!(added.status(), 200);
    let v1 = version_id(&added);

    let got = child(Uuid::nil()).send().await.unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-type"], SEGMENT);
    assert_eq!(got.headers()["x-version-id"], v1.to_string().as_str());
    assert_eq!(
        got.headers()["x-parent-version-id"],
        Uuid::nil().to_string().as_str()
    );
    assert_eq!(got.bytes().await.unwrap().as_ref(), body);

    // A snapshot round-trips too, through the plain URL.
    let snap: &'static [u8] = b"snapshot bytes";
    let put = post_raw(
        &push.base,
        &format!("add-snapshot/{v1}"),
        client,
        SNAPSHOT,
        snap,
    )
    .await;
    assert_eq!(put.status(), 200);
    let got = http
        .get(format!("{}/v1/client/snapshot", push.base))
        .header("X-Client-Id", client.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-type"], SNAPSHOT);
    assert_eq!(got.headers()["x-version-id"], v1.to_string().as_str());
    assert_eq!(got.bytes().await.unwrap().as_ref(), snap);

    // A missing client id: the server's 400 passes through.
    let no_id = http.get(format!("{dev_url}/v1/client/snapshot"));
    assert_eq!(status_of(no_id).await, 400);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_prefix_is_enforced() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |c| c.prefix = "/sync".into()).await;
    let root = push.base.trim_end_matches("/sync").to_string();
    let client = Uuid::new_v4();
    let http = reqwest::Client::new();
    let snapshot = |base: &str| {
        http.get(format!("{base}/v1/client/snapshot"))
            .header("X-Client-Id", client.to_string())
    };
    // Outside the prefix: prio-server's own 404, not forwarded.
    assert_eq!(status_of(snapshot(&root)).await, 404);
    assert_eq!(status_of(snapshot(&format!("{root}/syncx"))).await, 404);
    assert_eq!(
        status_of(http.post(format!("{root}/push/register"))).await,
        404
    );
    // Under it: forwarded (no snapshot yet is the server's 404, so check
    // with an upload instead).
    let added = add_version(&push.base, client, Uuid::nil()).await;
    assert_eq!(added.status(), 200);
    assert_eq!(status_of(http.get(format!("{root}/healthz"))).await, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn registration_is_refused_for_a_client_the_server_refuses() {
    if sync_url().is_none() {
        return;
    }
    let allowed = Uuid::new_v4();
    let Some(server) = AllowListServer::start(allowed).await else {
        return;
    };
    let push = Push::start(&server.url, |_| {}).await;
    let ep = Endpoint::start().await;
    let refused = Uuid::new_v4();

    assert_eq!(
        push.register(allowed, Uuid::new_v4(), &ep.url("ok-a"))
            .await,
        204
    );
    assert_eq!(
        push.register(refused, Uuid::new_v4(), &ep.url("ok-b"))
            .await,
        403
    );
    assert!(push.devices(refused).await.is_empty());

    // The proxy passes the server's 403 through unchanged.
    let resp = add_version(&push.device_url(Uuid::new_v4()), refused, Uuid::nil()).await;
    assert_eq!(resp.status(), 403);
    // Unregistering is checked the same way.
    let del = reqwest::Client::new()
        .delete(format!("{}/push/register", push.base))
        .header("X-Client-Id", refused.to_string())
        .body(format!(r#"{{"device":"{}"}}"#, Uuid::new_v4()));
    assert_eq!(status_of(del).await, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn pushes_coalesce_within_the_window() {
    let Some(url) = sync_url() else { return };
    let window = Duration::from_millis(500);
    let push = Push::start(&url, |c| c.coalesce = window).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let sender = push.device_url(Uuid::new_v4());
    push.register(client, Uuid::new_v4(), &ep.url("ok-b")).await;

    // Three uploads in quick succession: one push now, one merged push when
    // the window ends.
    let mut parent = Uuid::nil();
    for _ in 0..3 {
        let resp = add_version(&sender, client, parent).await;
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
    assert_eq!(add_version(&sender, client, parent).await.status(), 200);
    ep.wait_for("ok-b", 3).await;
    assert!(before.elapsed() < window, "took {:?}", before.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn gone_endpoints_drop_the_registration() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let (gone, missing, ok) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    push.register(client, gone, &ep.url("gone-1")).await;
    push.register(client, missing, &ep.url("missing-1")).await;
    push.register(client, ok, &ep.url("ok-1")).await;

    assert_eq!(
        add_version(&push.base, client, Uuid::nil()).await.status(),
        200
    );
    ep.wait_for("gone-1", 1).await;
    ep.wait_for("missing-1", 1).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(push.devices(client).await, vec![ok]);
    // No retries after a 404 or 410.
    assert_eq!(ep.count("gone-1"), 1);
    assert_eq!(ep.count("missing-1"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn failing_endpoints_are_retried_three_times_then_dropped() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let device = Uuid::new_v4();
    push.register(client, device, &ep.url("fail-1")).await;

    assert_eq!(
        add_version(&push.base, client, Uuid::nil()).await.status(),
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
    assert_eq!(push.devices(client).await, vec![device]);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_most_twenty_devices_the_oldest_is_dropped() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let client = Uuid::new_v4();
    let devices: Vec<Uuid> = (0..21).map(|_| Uuid::new_v4()).collect();
    for d in &devices[..20] {
        assert_eq!(
            push.register(client, *d, "https://push.example.com/up")
                .await,
            204
        );
    }
    // Re-registering the first makes the second the oldest.
    push.register(client, devices[0], "https://push.example.com/up")
        .await;
    push.register(client, devices[20], "https://push.example.com/up")
        .await;
    let now = push.devices(client).await;
    assert_eq!(now.len(), 20);
    assert!(!now.contains(&devices[1]));
    assert!(now.contains(&devices[0]));
    assert!(now.contains(&devices[20]));
}

#[tokio::test(flavor = "multi_thread")]
async fn register_validates_its_input() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |c| c.allow_http_endpoints = false).await;
    let client = Uuid::new_v4();
    let device = Uuid::new_v4();
    let http = reqwest::Client::new();
    let reg = |body: String| {
        http.post(format!("{}/push/register", push.base))
            .header("X-Client-Id", client.to_string())
            .header("Content-Type", "application/json")
            .body(body)
    };
    let json = |transport: &str, endpoint: &str| {
        serde_json::json!({ "device": device, "transport": transport, "endpoint": endpoint })
            .to_string()
    };

    // https only, unless ALLOW_HTTP_ENDPOINTS.
    assert_eq!(
        push.register(client, device, "http://push.example.com/up")
            .await,
        400
    );
    assert_eq!(
        push.register(client, device, "https://push.example.com/up")
            .await,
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
    assert_eq!(status_of(reg(r#"{"device":"nope"}"#.into())).await, 400);
    let no_id = http
        .post(format!("{}/push/register", push.base))
        .body(json("unifiedpush", "https://push.example.com/up"));
    assert_eq!(status_of(no_id).await, 400);
    let get = http.get(format!("{}/push/register", push.base));
    assert_eq!(status_of(get).await, 405);
    assert_eq!(push.devices(client).await, vec![device]);
}

#[tokio::test(flavor = "multi_thread")]
async fn unregister_removes_the_registration() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let device = Uuid::new_v4();
    push.register(client, device, &ep.url("ok-1")).await;
    let del = reqwest::Client::new()
        .delete(format!("{}/push/register", push.base))
        .header("X-Client-Id", client.to_string())
        .body(
            serde_json::json!({ "device": device, "transport": "unifiedpush", "endpoint": ep.url("ok-1") })
                .to_string(),
        );
    assert_eq!(status_of(del).await, 204);
    assert!(push.devices(client).await.is_empty());

    assert_eq!(
        add_version(&push.base, client, Uuid::nil()).await.status(),
        200
    );
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-1"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_upstream_is_a_502() {
    // No sync server needed: nothing listens on the upstream port.
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let push = Push::start(&format!("http://127.0.0.1:{port}"), |_| {}).await;
    let client = Uuid::new_v4();
    assert_eq!(
        add_version(&push.base, client, Uuid::nil()).await.status(),
        502
    );
    assert_eq!(
        push.register(client, Uuid::new_v4(), "https://push.example.com/up")
            .await,
        502
    );
    let health = reqwest::get(format!("{}/healthz", push.base))
        .await
        .unwrap();
    assert_eq!(health.status(), 200);
    assert_eq!(health.text().await.unwrap(), "ok");
}

#[tokio::test(flavor = "multi_thread")]
async fn endpoint_hosts_limit_registration() {
    let Some(url) = sync_url() else { return };
    let push = Push::start(&url, |c| {
        c.allow_http_endpoints = false;
        c.endpoint_hosts = Some(vec!["ntfy.example.com".into(), ".push.example.org".into()]);
    })
    .await;
    let client = Uuid::new_v4();
    let reg = |endpoint: &'static str| push.register(client, Uuid::new_v4(), endpoint);
    assert_eq!(reg("https://NTFY.example.com/up").await, 204);
    assert_eq!(reg("https://eu.push.example.org/up").await, 204);
    assert_eq!(reg("https://other.example.com/up").await, 400);
    assert_eq!(reg("https://push.example.org/up").await, 400);
    assert_eq!(push.devices(client).await.len(), 2);
}
