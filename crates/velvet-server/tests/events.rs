//! `GET push/events`: the live channel for open web apps.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use common::{TestServer, add_version, connect, now_ms, open, version_id};
use uuid::Uuid;
use velvet_server::accounts::db::{Account, SessionKind};
use velvet_server::accounts::scopes::Scopes;
use velvet_server::mail::MemoryMailer;
use velvet_server::{Config, ManualClock, VelvetServer};

/// An account with two device sessions: `(account, token A, token B)`.
async fn two_devices(server: &TestServer) -> (Account, String, String, Uuid) {
    let client = Uuid::new_v4();
    let account = server.account(client).await;
    let (_, a) = server.session(&account).await;
    let (_, b) = server.session(&account).await;
    (account, a, b, client)
}

#[tokio::test]
async fn an_upload_reaches_other_sessions_streams_not_the_senders() {
    let server = TestServer::start(|_| {}).await;
    let (_, a, b, client) = two_devices(&server).await;
    let mut from_a = open(&server, &a).await;
    let mut from_b = open(&server, &b).await;

    let resp = add_version(&server.s(&a), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);

    from_b.read_for(Duration::from_secs(1)).await;
    from_a.read_for(Duration::from_secs(1)).await;
    assert_eq!(from_b.syncs(), 1, "{:?}", from_b.text);
    assert_eq!(from_a.syncs(), 0, "{:?}", from_a.text);
}

#[tokio::test]
async fn uploads_in_the_window_are_coalesced() {
    let server = TestServer::start(|c| c.coalesce = Duration::from_millis(500)).await;
    let (_, a, b, client) = two_devices(&server).await;
    let mut from_b = open(&server, &b).await;

    let mut parent = Uuid::nil();
    for _ in 0..3 {
        let resp = add_version(&server.s(&a), client, parent).await;
        assert_eq!(resp.status(), 200);
        parent = version_id(&resp);
    }
    from_b.read_for(Duration::from_millis(250)).await;
    assert_eq!(from_b.syncs(), 1, "one event at once: {:?}", from_b.text);
    from_b.read_for(Duration::from_millis(1500)).await;
    assert_eq!(from_b.syncs(), 2, "one more at the window's end");
    let gap = from_b.sync_times[1] - from_b.sync_times[0];
    assert!(gap >= Duration::from_millis(400), "{gap:?}");
}

#[tokio::test]
async fn keepalive_comments_are_sent() {
    let server = TestServer::start(|c| c.limits.keepalive = Duration::from_millis(100)).await;
    let (_, _, b, _) = two_devices(&server).await;
    let mut s = open(&server, &b).await;
    s.read_for(Duration::from_millis(550)).await;
    assert!(s.text.matches(": k\n\n").count() >= 3, "{:?}", s.text);
    assert_eq!(s.syncs(), 0);
}

#[tokio::test]
async fn per_session_cap_closes_the_oldest() {
    let server = TestServer::start(|c| c.limits.event_streams_per_session = 2).await;
    let (_, _, b, _) = two_devices(&server).await;
    let mut first = open(&server, &b).await;
    let mut second = open(&server, &b).await;
    let mut third = open(&server, &b).await;
    assert!(first.ends_within(Duration::from_secs(1)).await);
    assert!(!second.ends_within(Duration::from_millis(300)).await);
    assert!(!third.ends_within(Duration::from_millis(300)).await);
}

#[tokio::test]
async fn server_wide_cap_answers_503() {
    let server = TestServer::start(|c| c.limits.event_streams = 1).await;
    let (_, _, b, _) = two_devices(&server).await;
    let _held = open(&server, &b).await;
    let other = server.account(Uuid::new_v4()).await;
    let (_, token) = server.session(&other).await;
    let resp = connect(&server, &token).await;
    assert_eq!(resp.status(), 503);
    assert_eq!(resp.headers()["retry-after"], "5");
    let body: serde_json::Value = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap();
    assert_eq!(body["error"], "busy");
}

#[tokio::test]
async fn an_expired_session_stream_closes() {
    let clock = Arc::new(ManualClock::default());
    let c = clock.clone();
    let server = TestServer::start_with(
        |cfg| cfg.limits.liveness_check = Duration::from_millis(100),
        move |cfg| VelvetServer::with_mailer(cfg, Arc::new(MemoryMailer::default()), c).unwrap(),
    )
    .await;
    let (account, a, _, client) = two_devices(&server).await;
    let (_, token) = server
        .db
        .create_session(
            account.id,
            SessionKind::Token,
            "ci",
            Scopes::ALL,
            Some(now_ms() + 60_000),
            now_ms(),
        )
        .await
        .unwrap();
    let mut live = open(&server, &token).await;
    assert!(!live.ends_within(Duration::from_millis(300)).await);

    clock.advance(Duration::from_secs(120));
    assert!(live.ends_within(Duration::from_secs(2)).await);

    // Nothing more reaches it.
    let resp = add_version(&server.s(&a), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    live.read_for(Duration::from_millis(500)).await;
    assert_eq!(live.syncs(), 0);
}

#[tokio::test]
async fn zero_turns_the_channel_off() {
    for tweak in [
        (|c: &mut Config| c.limits.event_streams_per_session = 0) as fn(&mut Config),
        |c| c.limits.event_streams_per_account = 0,
        |c| c.limits.event_streams = 0,
    ] {
        let server = TestServer::start(tweak).await;
        let (_, _, b, _) = two_devices(&server).await;
        assert_eq!(connect(&server, &b).await.status(), 404);
    }
}

#[tokio::test]
async fn shutdown_closes_streams() {
    let server = TestServer::start(|_| {}).await;
    let (_, _, b, _) = two_devices(&server).await;

    // The same router, served with a graceful shutdown as the binary does.
    let service = server.service.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let streams = service.clone();
    let app = service
        .router()
        .into_make_service_with_connect_info::<SocketAddr>();
    let serving = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = stopped.await;
                streams.close_streams();
            })
            .await
            .unwrap();
    });
    let resp = reqwest::Client::new()
        .get(format!("http://{addr}/push/events"))
        .bearer_auth(&b)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let _ = stop.send(());
    tokio::time::timeout(Duration::from_secs(2), serving)
        .await
        .expect("shutdown completes with a stream open")
        .unwrap();
    drop(resp);
}

#[tokio::test]
async fn a_lone_late_sync_is_one_event() {
    let server = TestServer::start(|c| c.coalesce = Duration::from_millis(200)).await;
    let (_, a, b, client) = two_devices(&server).await;
    let mut from_b = open(&server, &b).await;

    let first = add_version(&server.s(&a), client, Uuid::nil()).await;
    assert_eq!(first.status(), 200);
    from_b.read_for(Duration::from_millis(500)).await;
    assert_eq!(from_b.syncs(), 1);

    // Well past the window: one event at once, and nothing after it.
    let second = add_version(&server.s(&a), client, version_id(&first)).await;
    assert_eq!(second.status(), 200);
    from_b.read_for(Duration::from_millis(800)).await;
    assert_eq!(from_b.syncs(), 2, "{:?}", from_b.text);
}

#[tokio::test]
async fn a_client_that_leaves_frees_its_slot() {
    let server = TestServer::start(|c| c.limits.event_streams = 1).await;
    let (_, _, b, _) = two_devices(&server).await;
    let held = connect(&server, &b).await;
    assert_eq!(held.status(), 200);
    assert_eq!(connect(&server, &b).await.status(), 503);
    drop(held);

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let again = connect(&server, &b).await;
        if again.status() == 200 {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "slot never freed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_revoked_session_hears_one_goodbye_sync() {
    let server = TestServer::start(|c| c.limits.liveness_check = Duration::from_secs(60)).await;
    let (account, a, b, client) = two_devices(&server).await;
    let mut from_b = open(&server, &b).await;
    let b_id = server.db.sessions(account.id).await.unwrap()[1].id;
    assert!(server.db.revoke_session(b_id).await.unwrap());

    // The upload's `sync` finds the session dead: one goodbye, then the end.
    let resp = add_version(&server.s(&a), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    assert!(from_b.ends_within(Duration::from_secs(2)).await);
    assert_eq!(from_b.syncs(), 1, "{:?}", from_b.text);
}
