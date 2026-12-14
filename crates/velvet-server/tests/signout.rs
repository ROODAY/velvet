//! Sign-out tells the sessions it revokes to sync first: a push to their
//! registered endpoint and a `sync` event that ends their open streams. The
//! session that asks for the revoke is never notified (a logout sends it
//! nothing, but its own other streams close).

mod common;

use std::time::Duration;

use common::{Endpoint, Stream, TestServer, add_version, open, version_id};
use serde_json::{Value, json};
use uuid::Uuid;
use velvet_server::accounts::db::{Account, EmailPurpose};
use velvet_server::testing::Receiver;
use velvet_server::{PUSH_BODY, SignupMode};

const PASSWORD: &str = "correct horse";

async fn server() -> TestServer {
    TestServer::start(|c| {
        c.signup = SignupMode::Open;
        c.coalesce = Duration::from_millis(50);
    })
    .await
}

async fn post(
    server: &TestServer,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> reqwest::Response {
    let mut req = reqwest::Client::new()
        .post(format!("{}/account/api/{path}", server.base))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    req.send().await.unwrap()
}

/// A signed-up account: its caller device's token, the account and client id.
async fn signup(server: &TestServer) -> (String, Account, Uuid) {
    let resp = post(
        server,
        "signup",
        None,
        json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "caller" }),
    )
    .await;
    assert_eq!(resp.status(), 201);
    let body: Value = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap();
    let client = Uuid::parse_str(body["client_id"].as_str().unwrap()).unwrap();
    let account = server
        .db
        .account_by_client_id(client)
        .await
        .unwrap()
        .unwrap();
    (body["token"].as_str().unwrap().to_string(), account, client)
}

/// A device session with a registered fake endpoint and an open stream.
struct Device {
    token: String,
    id: i64,
    name: String,
    receiver: Option<Receiver>,
    stream: Stream,
}

async fn device(server: &TestServer, push: &Endpoint, account: &Account, name: &str) -> Device {
    let (session, token) = server.session(account).await;
    let receiver = Receiver::new();
    assert_eq!(
        server
            .register_for(&token, &push.url(name), &receiver)
            .await,
        204
    );
    let stream = open(server, &token).await;
    Device {
        token,
        id: session.id,
        name: name.to_string(),
        receiver: Some(receiver),
        stream,
    }
}

impl Device {
    /// It got exactly one decryptable push, one `sync` event, and its
    /// stream ended.
    async fn assert_notified(&mut self, push: &Endpoint) {
        push.wait_for(&self.name, 1).await;
        assert!(self.stream.ends_within(Duration::from_secs(2)).await);
        assert_eq!(self.stream.syncs(), 1, "{:?}", self.stream.text);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let hits = push.hits(&self.name);
        assert_eq!(hits.len(), 1);
        let receiver = self.receiver.take().unwrap();
        assert_eq!(hits[0].decrypt(receiver), PUSH_BODY.as_bytes());
    }

    /// It got nothing and its stream is still open.
    async fn assert_untouched(&mut self, push: &Endpoint) {
        assert!(!self.stream.ends_within(Duration::from_millis(500)).await);
        assert_eq!(self.stream.syncs(), 0, "{:?}", self.stream.text);
        assert_eq!(push.count(&self.name), 0);
    }
}

async fn signed_out(server: &TestServer, token: &str) -> bool {
    let resp = reqwest::Client::new()
        .get(format!("{}/account/api/me", server.base))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    resp.status() == 401
}

#[tokio::test]
async fn logout_closes_its_own_streams_without_a_push() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (_caller, account, _) = signup(&server).await;
    let mut me = device(&server, &push, &account, "me").await;
    let mut other_tab = open(&server, &me.token).await;
    let mut other = device(&server, &push, &account, "other").await;

    let resp = post(&server, "logout", Some(&me.token), json!({})).await;
    assert_eq!(resp.status(), 204);

    assert!(me.stream.ends_within(Duration::from_secs(2)).await);
    assert!(other_tab.ends_within(Duration::from_secs(2)).await);
    assert_eq!(me.stream.syncs(), 1);
    assert_eq!(other_tab.syncs(), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(push.count("me"), 0, "the device that asked gets no push");
    other.assert_untouched(&push).await;
}

#[tokio::test]
async fn revoking_a_device_pushes_it_and_closes_its_stream() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (caller, account, _) = signup(&server).await;
    let mut victim = device(&server, &push, &account, "victim").await;
    let mut survivor = device(&server, &push, &account, "survivor").await;

    let resp = reqwest::Client::new()
        .delete(format!(
            "{}/account/api/sessions/{}",
            server.base, victim.id
        ))
        .bearer_auth(&caller)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 204);

    victim.assert_notified(&push).await;
    survivor.assert_untouched(&push).await;
    assert!(signed_out(&server, &victim.token).await);
}

#[tokio::test]
async fn revoking_yourself_sends_no_push() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (_, account, _) = signup(&server).await;
    let mut me = device(&server, &push, &account, "me").await;

    let resp = reqwest::Client::new()
        .delete(format!("{}/account/api/sessions/{}", server.base, me.id))
        .bearer_auth(&me.token)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 204);
    assert!(me.stream.ends_within(Duration::from_secs(2)).await);
    assert_eq!(me.stream.syncs(), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(push.count("me"), 0);
}

#[tokio::test]
async fn a_failed_revoke_notifies_nobody() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (caller, account, _) = signup(&server).await;
    let mut other = device(&server, &push, &account, "other").await;
    // An unknown id: 404, and nobody is told.
    let resp = reqwest::Client::new()
        .delete(format!("{}/account/api/sessions/999999", server.base))
        .bearer_auth(&caller)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    other.assert_untouched(&push).await;
}

#[tokio::test]
async fn password_change_notifies_the_sessions_it_revokes() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (caller, account, _) = signup(&server).await;
    let mut listed = device(&server, &push, &account, "listed").await;
    let mut kept = device(&server, &push, &account, "kept").await;

    let resp = post(
        &server,
        "password",
        Some(&caller),
        json!({ "password": PASSWORD, "new_password": "battery staple", "revoke": [listed.id] }),
    )
    .await;
    assert_eq!(resp.status(), 204);

    listed.assert_notified(&push).await;
    kept.assert_untouched(&push).await;
}

#[tokio::test]
async fn reset_notifies_every_session() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (_, account, _) = signup(&server).await;
    let mut a = device(&server, &push, &account, "a").await;
    let mut b = device(&server, &push, &account, "b").await;
    let now = common::now_ms();
    let (_, link) = server
        .db
        .create_email_token(account.id, EmailPurpose::Reset, now + 60_000, now)
        .await
        .unwrap();

    let resp = post(
        &server,
        "reset/confirm",
        None,
        json!({ "token": link, "new_password": "battery staple" }),
    )
    .await;
    assert_eq!(resp.status(), 204);

    a.assert_notified(&push).await;
    b.assert_notified(&push).await;
}

#[tokio::test]
async fn rotation_commit_notifies_every_other_session() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (caller, account, _) = signup(&server).await;
    let mut a = device(&server, &push, &account, "a").await;
    let mut b = device(&server, &push, &account, "b").await;
    // The caller's own streams and registration are not told.
    assert_eq!(server.register(&caller, &push.url("caller")).await, 204);
    let mut caller_stream = open(&server, &caller).await;

    let begun = post(
        &server,
        "rotate/begin",
        Some(&caller),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(begun.status(), 200);
    let body: Value = serde_json::from_slice(&begun.bytes().await.unwrap()).unwrap();
    let pending = Uuid::parse_str(body["pending_client_id"].as_str().unwrap()).unwrap();
    let up = add_version(&server.s(&caller), pending, Uuid::nil()).await;
    assert_eq!(up.status(), 200);
    // Nothing yet: the rotation is not committed.
    a.assert_untouched(&push).await;

    let done = post(
        &server,
        "rotate/commit",
        Some(&caller),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(done.status(), 200);

    a.assert_notified(&push).await;
    b.assert_notified(&push).await;
    caller_stream.read_for(Duration::from_millis(400)).await;
    assert_eq!(push.count("caller"), 0);
    assert!(!caller_stream.ends_within(Duration::from_millis(100)).await);
}

#[tokio::test]
async fn account_deletion_notifies_every_other_session() {
    let server = server().await;
    let push = Endpoint::start().await;
    let (caller, account, _) = signup(&server).await;
    let mut a = device(&server, &push, &account, "a").await;
    let mut b = device(&server, &push, &account, "b").await;

    let resp = post(
        &server,
        "delete",
        Some(&caller),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(resp.status(), 204);

    a.assert_notified(&push).await;
    b.assert_notified(&push).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revoke_inside_the_push_window_still_notifies() {
    // A long window: the revoke's push is held until it ends, by which time
    // the revoke has deleted the device's registration.
    let window = Duration::from_millis(600);
    let server = TestServer::start(|c| {
        c.signup = SignupMode::Open;
        c.coalesce = window;
    })
    .await;
    let push = Endpoint::start().await;
    let (caller, account, client) = signup(&server).await;
    let mut victim = device(&server, &push, &account, "victim").await;

    // An upload pushes the device and opens its window.
    let base = server.s(&caller);
    assert_eq!(add_version(&base, client, Uuid::nil()).await.status(), 200);
    push.wait_for("victim", 1).await;

    let resp = reqwest::Client::new()
        .delete(format!(
            "{}/account/api/sessions/{}",
            server.base, victim.id
        ))
        .bearer_auth(&caller)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 204);

    push.wait_for("victim", 2).await;
    let hits = push.hits("victim");
    assert_eq!(hits.len(), 2);
    assert_eq!(
        hits[1].decrypt(victim.receiver.take().unwrap()),
        PUSH_BODY.as_bytes()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_registration_inside_the_push_window_gets_the_trailing_push() {
    let window = Duration::from_millis(600);
    let server = TestServer::start(|c| {
        c.signup = SignupMode::Open;
        c.coalesce = window;
    })
    .await;
    let push = Endpoint::start().await;
    let (caller, account, client) = signup(&server).await;
    let mut dev = device(&server, &push, &account, "old").await;

    let base = server.s(&caller);
    let first = add_version(&base, client, Uuid::nil()).await;
    assert_eq!(first.status(), 200);
    push.wait_for("old", 1).await;

    // Another upload lands in the window (its target is the old endpoint),
    // then the device registers again with another endpoint and new keys.
    let parent = version_id(&first);
    assert_eq!(add_version(&base, client, parent).await.status(), 200);
    let receiver = Receiver::new();
    assert_eq!(
        server
            .register_for(&dev.token, &push.url("new"), &receiver)
            .await,
        204
    );

    push.wait_for("new", 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(push.count("old"), 1, "nothing more to the old endpoint");
    let hits = push.hits("new");
    assert_eq!(hits[0].decrypt(receiver), PUSH_BODY.as_bytes());
    dev.receiver = None;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweeper_closes_the_streams_of_expired_sessions() {
    use velvet_server::accounts::db::SessionKind;
    use velvet_server::accounts::scopes::Scopes;
    let server = server().await;
    let (_caller, account, _) = signup(&server).await;
    let now = common::now_ms();
    let (_, token) = server
        .db
        .create_session(
            account.id,
            SessionKind::Token,
            "short",
            Scopes::ALL,
            Some(now + 1500),
            now,
        )
        .await
        .unwrap();
    let mut stream = open(&server, &token).await;
    server.service.sweep().await;
    assert!(
        !stream.ends_within(Duration::from_millis(300)).await,
        "not expired yet: the stream stays open"
    );
    tokio::time::sleep(Duration::from_millis(1500)).await;
    server.service.sweep().await;
    assert!(stream.ends_within(Duration::from_secs(2)).await);
    assert_eq!(stream.syncs(), 1, "{:?}", stream.text);
}
