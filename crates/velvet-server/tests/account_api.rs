//! The account API (`<prefix>/account/api/*`) and push registration by
//! session.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{Endpoint, TestServer, add_version, now_ms};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;
use velvet_core::account::{AccountApi, ReqwestHttp};
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::sync::{ServerUrl, Session};
use velvet_core::test_support::{PlainClient, today};
use velvet_core::views::list_view;
use velvet_core::{ListKey, NewTask};
use velvet_server::PUSH_BODY;
use velvet_server::sync::storage::SyncStorage;
use velvet_server::testing::Receiver;
use velvet_server::{Config, SignupMode};

/// 0.4's `velvet_core::account::Me`, whose `allow_taskwarrior` has no default.
#[derive(serde::Deserialize)]
#[allow(dead_code)]
struct Me04 {
    email: String,
    email_verified: bool,
    client_id: Uuid,
    key_format: u8,
    allow_taskwarrior: bool,
}

/// Longer than the tests' 300 ms coalescing window.
const SETTLE: Duration = Duration::from_millis(600);

const PASSWORD: &str = "correct horse";

async fn open() -> TestServer {
    TestServer::start(|c| c.signup = SignupMode::Open).await
}

async fn server(tweak: impl FnOnce(&mut Config)) -> TestServer {
    TestServer::start(tweak).await
}

/// A response: status, JSON body (`Null` if empty) and `Retry-After`.
struct Answer {
    status: u16,
    body: Value,
    retry_after: Option<String>,
}

impl Answer {
    fn error(&self) -> &str {
        self.body["error"].as_str().unwrap_or("")
    }
}

/// `method <base>/account/api/<path>`, with a bearer token and a JSON body.
async fn call(
    server: &TestServer,
    method: reqwest::Method,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Answer {
    let mut req =
        reqwest::Client::new().request(method, format!("{}/account/api/{path}", server.base));
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    if let Some(body) = body {
        req = req
            .header("Content-Type", "application/json")
            .body(body.to_string());
    }
    let resp = req.send().await.unwrap();
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = resp.bytes().await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Answer {
        status,
        body,
        retry_after,
    }
}

async fn get(server: &TestServer, path: &str, token: Option<&str>) -> Answer {
    call(server, reqwest::Method::GET, path, token, None).await
}

async fn post(server: &TestServer, path: &str, token: Option<&str>, body: Value) -> Answer {
    call(server, reqwest::Method::POST, path, token, Some(body)).await
}

async fn delete(server: &TestServer, path: &str, token: &str) -> Answer {
    call(server, reqwest::Method::DELETE, path, Some(token), None).await
}

async fn signup(server: &TestServer, email: &str) -> Answer {
    post(
        server,
        "signup",
        None,
        json!({ "email": email, "password": PASSWORD, "device_name": "phone" }),
    )
    .await
}

async fn login(server: &TestServer, email: &str, password: &str) -> Answer {
    post(
        server,
        "login",
        None,
        json!({ "email": email, "password": password, "device_name": "laptop" }),
    )
    .await
}

fn token_of(a: &Answer) -> String {
    a.body["token"].as_str().unwrap().to_string()
}

/// A new token with `scopes`, created by the device session `device`.
async fn token(server: &TestServer, device: &str, scopes: &[&str]) -> String {
    let made = post(
        server,
        "tokens",
        Some(device),
        json!({ "name": "agent", "scopes": scopes }),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.body);
    token_of(&made)
}

/// The ids of the session list, as `token` sees it.
async fn session_ids(server: &TestServer, token: &str) -> Vec<i64> {
    let list = get(server, "sessions", Some(token)).await;
    assert_eq!(list.status, 200, "{}", list.body);
    list.body
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_i64().unwrap())
        .collect()
}

/// The calling session's id.
async fn current_id(server: &TestServer, token: &str) -> i64 {
    let list = get(server, "sessions", Some(token)).await;
    list.body
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["current"] == json!(true))
        .unwrap()["id"]
        .as_i64()
        .unwrap()
}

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

#[tokio::test(flavor = "multi_thread")]
async fn info_reports_mode_and_smtp() {
    for (mode, name) in [
        (SignupMode::Closed, "closed"),
        (SignupMode::Invite, "invite"),
        (SignupMode::Open, "open"),
    ] {
        let s = server(|c| c.signup = mode).await;
        let info = get(&s, "info", None).await;
        assert_eq!(info.status, 200);
        assert_eq!(info.body["signup"], json!(name));
        assert_eq!(info.body["smtp"], json!(false));
        assert_eq!(info.body["version"], json!(env!("CARGO_PKG_VERSION")));
    }
    // The default is closed.
    let s = TestServer::start(|_| {}).await;
    assert_eq!(get(&s, "info", None).await.body["signup"], json!("closed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_modes_are_supersets() {
    // Closed: only the operator makes accounts.
    let s = server(|c| c.signup = SignupMode::Closed).await;
    let closed = signup(&s, "ana@example.com").await;
    assert_eq!((closed.status, closed.error()), (403, "signup_closed"));

    // Invite: a valid, unused code is needed.
    let s = server(|c| c.signup = SignupMode::Invite).await;
    let none = signup(&s, "ana@example.com").await;
    assert_eq!((none.status, none.error()), (403, "invite_invalid"));
    let (_, code) =
        s.db.create_invite(None, now_ms() + 60_000, now_ms())
            .await
            .unwrap();
    let with = |email: &str, invite: &str| json!({ "email": email, "password": PASSWORD, "invite": invite, "device_name": "phone" });
    let bad = post(&s, "signup", None, with("ana@example.com", "nope")).await;
    assert_eq!((bad.status, bad.error()), (403, "invite_invalid"));
    let ok = post(&s, "signup", None, with("ana@example.com", &code)).await;
    assert_eq!(ok.status, 201, "{}", ok.body);
    assert_eq!(ok.body["key_format"], json!(2));
    let used = post(&s, "signup", None, with("bo@example.com", &code)).await;
    assert_eq!((used.status, used.error()), (403, "invite_invalid"));

    // Open: no code needed.
    let s = open().await;
    let ok = signup(&s, "Ana@Example.com ").await;
    assert_eq!(ok.status, 201, "{}", ok.body);
    let client_id = Uuid::parse_str(ok.body["client_id"].as_str().unwrap()).unwrap();
    assert_eq!(ok.body["key_format"], json!(2));
    let account =
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .unwrap();
    assert_eq!(account.client_id, client_id);
    assert!(!account.email_verified);
    // One address, one account.
    let again = signup(&s, "ana@example.com").await;
    assert_eq!((again.status, again.error()), (409, "email_taken"));
    // Bad input.
    let bad = signup(&s, "not an address").await;
    assert_eq!((bad.status, bad.error()), (400, "email_invalid"));
    let short = post(
        &s,
        "signup",
        None,
        json!({ "email": "bo@example.com", "password": "short", "device_name": "phone" }),
    )
    .await;
    assert_eq!((short.status, short.error()), (400, "password_too_short"));
    let long = post(
        &s,
        "signup",
        None,
        json!({ "email": "bo@example.com", "password": "a".repeat(1025), "device_name": "phone" }),
    )
    .await;
    assert_eq!((long.status, long.error()), (400, "password_too_long"));
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_then_sync_on_the_session_route() {
    let s = TestServer::start(|c| {
        c.signup = SignupMode::Open;
        c.prefix = "/sync".into();
    })
    .await;
    let made = signup(&s, "ana@example.com").await;
    assert_eq!(made.status, 201, "{}", made.body);
    let client_id = Uuid::parse_str(made.body["client_id"].as_str().unwrap()).unwrap();
    let mut key = PlainClient::new(&s.s(&token_of(&made)));
    key.client_id = client_id;

    let e = Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap();
    e.exec(Command::AddTask(new_task("hello"))).await.unwrap();
    e.sync(key.config(false)).await.unwrap();

    // A second device signs in and gets the task.
    let second = login(&s, "ana@example.com", PASSWORD).await;
    assert_eq!(second.status, 200, "{}", second.body);
    assert_eq!(second.body["client_id"], json!(client_id.to_string()));
    let other = PlainClient {
        url: s.s(&token_of(&second)),
        ..key.clone()
    };
    let e2 = Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap();
    e2.sync(other.config(false)).await.unwrap();
    assert_eq!(titles(&e2), ["hello"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn login_wrong_and_unknown_are_identical() {
    let s = open().await;
    assert_eq!(signup(&s, "ana@example.com").await.status, 201);
    let wrong = login(&s, "ana@example.com", "wrong password").await;
    let unknown = login(&s, "nobody@example.com", "wrong password").await;
    assert_eq!((wrong.status, wrong.error()), (401, "wrong_credentials"));
    assert_eq!(wrong.status, unknown.status);
    assert_eq!(wrong.body, unknown.body);
    // The right password, any case: signed in.
    let ok = login(&s, " ANA@example.com", PASSWORD).await;
    assert_eq!(ok.status, 200, "{}", ok.body);
    assert_eq!(ok.body["key_format"], json!(2));

    // A disabled account says so, but only with the right password.
    let account =
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .unwrap();
    s.db.set_disabled(account.id, true).await.unwrap();
    let off = login(&s, "ana@example.com", PASSWORD).await;
    assert_eq!((off.status, off.error()), (403, "account_disabled"));
    let off_wrong = login(&s, "ana@example.com", "wrong password").await;
    assert_eq!(off_wrong.body, unknown.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn login_is_rate_limited() {
    let s = open().await;
    assert_eq!(signup(&s, "ana@example.com").await.status, 201);
    for i in 0..10 {
        let tried = login(&s, "ana@example.com", "wrong password").await;
        assert_eq!(tried.status, 401, "try {i}");
    }
    let limited = login(&s, "ana@example.com", PASSWORD).await;
    assert_eq!((limited.status, limited.error()), (429, "rate_limited"));
    let after: u64 = limited.retry_after.expect("Retry-After").parse().unwrap();
    assert!((1..=60).contains(&after), "{after}");
    // Another address from the same IP still gets its own tries.
    let other = login(&s, "bo@example.com", "wrong password").await;
    assert_eq!(other.status, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn token_scopes_are_enforced() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);

    // No token, a bad token: signed out.
    assert_eq!(get(&s, "me", None).await.error(), "signed_out");
    let bad = get(&s, "me", Some("no-such-token")).await;
    assert_eq!((bad.status, bad.error()), (401, "signed_out"));

    let sync_only = token(&s, &device, &["sync"]).await;
    let refused = get(&s, "me", Some(&sync_only)).await;
    assert_eq!((refused.status, refused.error()), (403, "missing_scope"));
    assert_eq!(refused.body["scope"], json!("account:read"));
    let refused = get(&s, "sessions", Some(&sync_only)).await;
    assert_eq!(refused.body["scope"], json!("account:read"));
    let refused = post(
        &s,
        "tokens",
        Some(&sync_only),
        json!({ "name": "x", "scopes": [] }),
    )
    .await;
    assert_eq!(refused.body["scope"], json!("tokens:write"));

    let reader = token(&s, &device, &["account:read"]).await;
    let me = get(&s, "me", Some(&reader)).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.body["email"], json!("ana@example.com"));
    assert_eq!(me.body["email_verified"], json!(false));
    assert_eq!(me.body["key_format"], json!(2));
    let mut fields: Vec<&str> = me
        .body
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.as_str())
        .collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            "allow_taskwarrior",
            "client_id",
            "email",
            "email_verified",
            "key_format",
            "uid"
        ]
    );
    // 0.4 clients require `allow_taskwarrior`; it stays `false` until 1.0.
    assert_eq!(me.body["allow_taskwarrior"], json!(false));
    let old: Me04 = serde_json::from_value(me.body.clone()).unwrap();
    assert!(!old.allow_taskwarrior);
    assert_eq!(old.key_format, 2);
    // And 0.5's `Me` ignores it.
    let new: velvet_core::account::Me = serde_json::from_value(me.body.clone()).unwrap();
    assert_eq!(new.email, "ana@example.com");
    assert_eq!(new.key_format, 2);
    // The session list shows the token's scopes and marks the caller.
    let list = get(&s, "sessions", Some(&reader)).await;
    let list = list.body.as_array().unwrap();
    assert_eq!(list.len(), 3);
    let me = list.iter().find(|s| s["current"] == json!(true)).unwrap();
    assert_eq!(me["kind"], json!("token"));
    assert_eq!(me["scopes"], json!(["account:read", "sync"]));
    let phone = list.iter().find(|s| s["kind"] == json!("device")).unwrap();
    assert_eq!(phone["name"], json!("phone"));
    assert_eq!(phone["expires_ms"], Value::Null);

    // Revoking another session needs devices:write; a token may revoke itself.
    let phone_id = phone["id"].as_i64().unwrap();
    let refused = delete(&s, &format!("sessions/{phone_id}"), &reader).await;
    assert_eq!(refused.body["scope"], json!("devices:write"));
    let own = current_id(&s, &reader).await;
    assert_eq!(
        delete(&s, &format!("sessions/{own}"), &reader).await.status,
        204
    );
    assert_eq!(get(&s, "me", Some(&reader)).await.error(), "signed_out");

    // Another account's session id looks like an unknown one.
    let bo = token_of(&signup(&s, "bo@example.com").await);
    let bo_id = current_id(&s, &bo).await;
    let theirs = delete(&s, &format!("sessions/{bo_id}"), &device).await;
    let unknown = delete(&s, "sessions/999999", &device).await;
    assert_eq!((theirs.status, theirs.error()), (404, "not_found"));
    assert_eq!(theirs.body, unknown.body);
    assert_eq!(get(&s, "me", Some(&bo)).await.status, 200);

    // Unknown scopes and bad expiries.
    let unknown = post(
        &s,
        "tokens",
        Some(&device),
        json!({ "name": "x", "scopes": ["admin"] }),
    )
    .await;
    assert_eq!((unknown.status, unknown.error()), (400, "unknown_scope"));
    // Removed in 0.5.
    let removed = post(
        &s,
        "tokens",
        Some(&device),
        json!({ "name": "x", "scopes": ["sync", "taskwarrior"] }),
    )
    .await;
    assert_eq!((removed.status, removed.error()), (400, "unknown_scope"));
    let days = post(
        &s,
        "tokens",
        Some(&device),
        json!({ "name": "x", "scopes": [], "expires_days": 7 }),
    )
    .await;
    assert_eq!((days.status, days.error()), (400, "expires_invalid"));
    let expiring = post(
        &s,
        "tokens",
        Some(&device),
        json!({ "name": "x", "scopes": [], "expires_days": 30 }),
    )
    .await;
    assert_eq!(expiring.status, 201);
    assert!(expiring.body["id"].as_i64().is_some());

    // Logout revokes the caller.
    let out = call(&s, reqwest::Method::POST, "logout", Some(&device), None).await;
    assert_eq!(out.status, 204);
    assert_eq!(get(&s, "me", Some(&device)).await.error(), "signed_out");
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_cannot_exceed_their_creator() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);
    let maker = token(&s, &device, &["tokens:write", "account:read"]).await;
    let wider = post(
        &s,
        "tokens",
        Some(&maker),
        json!({ "name": "x", "scopes": ["pair"] }),
    )
    .await;
    assert_eq!((wider.status, wider.error()), (403, "scope_exceeds_caller"));
    // Within its own scopes: fine.
    let narrower = post(
        &s,
        "tokens",
        Some(&maker),
        json!({ "name": "x", "scopes": ["account:read"] }),
    )
    .await;
    assert_eq!(narrower.status, 201, "{}", narrower.body);

    // A token that expires can't make one that outlives it.
    let made = post(
        &s,
        "tokens",
        Some(&device),
        json!({ "name": "short", "scopes": ["tokens:write"], "expires_days": 30 }),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let short = token_of(&made);
    let child = |extra: Value| {
        let mut body = json!({ "name": "child", "scopes": [] });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        post(&s, "tokens", Some(&short), body)
    };
    let day = 24 * 60 * 60 * 1000;
    for extra in [
        json!({}),
        json!({ "expires_days": 90 }),
        json!({ "expires_ms": now_ms() + 31 * day }),
    ] {
        let refused = child(extra.clone()).await;
        assert_eq!(
            (refused.status, refused.error()),
            (403, "expiry_exceeds_caller"),
            "{extra}"
        );
    }
    let sooner = child(json!({ "expires_ms": now_ms() + day })).await;
    assert_eq!(sooner.status, 201, "{}", sooner.body);
    // The same 30 days (it ends a moment after the parent's): refused too.
    let same = child(json!({ "expires_days": 30 })).await;
    assert_eq!(same.error(), "expiry_exceeds_caller");
}

#[tokio::test(flavor = "multi_thread")]
async fn password_change_needs_a_device_and_the_password() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);
    let listed = token_of(&login(&s, "ana@example.com", PASSWORD).await);
    let kept = token_of(&login(&s, "ana@example.com", PASSWORD).await);
    let listed_id = current_id(&s, &listed).await;
    let device_id = current_id(&s, &device).await;
    let agent = token(
        &s,
        &device,
        &["account:read", "devices:write", "tokens:write"],
    )
    .await;
    let change = |password: &str, revoke: Vec<i64>| json!({ "password": password, "new_password": "battery staple", "revoke": revoke });

    let by_token = post(&s, "password", Some(&agent), change(PASSWORD, vec![])).await;
    assert_eq!(
        (by_token.status, by_token.error()),
        (403, "device_required")
    );
    let wrong = post(&s, "password", Some(&device), change("nope", vec![])).await;
    assert_eq!((wrong.status, wrong.error()), (401, "wrong_password"));
    let short = post(
        &s,
        "password",
        Some(&device),
        json!({ "password": PASSWORD, "new_password": "short", "revoke": [] }),
    )
    .await;
    assert_eq!((short.status, short.error()), (400, "password_too_short"));
    assert_eq!(login(&s, "ana@example.com", PASSWORD).await.status, 200);

    // The caller is never revoked, even when listed.
    let ok = post(
        &s,
        "password",
        Some(&device),
        change(PASSWORD, vec![listed_id, device_id]),
    )
    .await;
    assert_eq!(ok.status, 204, "{}", ok.body);
    assert_eq!(get(&s, "me", Some(&listed)).await.error(), "signed_out");
    assert_eq!(get(&s, "me", Some(&kept)).await.status, 200);
    assert_eq!(get(&s, "me", Some(&device)).await.status, 200);
    assert!(!session_ids(&s, &device).await.contains(&listed_id));
    // The new password signs in; the old one doesn't.
    assert_eq!(login(&s, "ana@example.com", PASSWORD).await.status, 401);
    assert_eq!(
        login(&s, "ana@example.com", "battery staple").await.status,
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn password_check_answers_204_for_the_right_password_and_401_otherwise() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);
    let right = post(
        &s,
        "password/check",
        Some(&device),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(right.status, 204, "{}", right.body);
    let wrong = post(
        &s,
        "password/check",
        Some(&device),
        json!({ "password": "nope" }),
    )
    .await;
    assert_eq!((wrong.status, wrong.error()), (401, "wrong_password"));
    let signed_out = post(&s, "password/check", None, json!({ "password": PASSWORD })).await;
    assert_eq!((signed_out.status, signed_out.error()), (401, "signed_out"));
}

#[tokio::test(flavor = "multi_thread")]
async fn password_check_refuses_an_agent_token() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);
    let all = [
        "account:read",
        "devices:write",
        "tokens:write",
        "pair",
        "sync",
    ];
    let agent = token(&s, &device, &all).await;
    let by_token = post(
        &s,
        "password/check",
        Some(&agent),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(
        (by_token.status, by_token.error()),
        (403, "device_required")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn password_check_is_rate_limited() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);
    for i in 0..10 {
        let tried = post(
            &s,
            "password/check",
            Some(&device),
            json!({ "password": "nope" }),
        )
        .await;
        assert_eq!(tried.status, 401, "try {i}");
    }
    let limited = post(
        &s,
        "password/check",
        Some(&device),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!((limited.status, limited.error()), (429, "rate_limited"));
    assert!(limited.retry_after.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invite_survives_a_signup_refused_as_email_taken() {
    let s = server(|c| c.signup = SignupMode::Invite).await;
    let invite = || async {
        s.db.create_invite(None, now_ms() + 60_000, now_ms())
            .await
            .unwrap()
            .1
    };
    let with = |email: &str, invite: &str| json!({ "email": email, "password": PASSWORD, "invite": invite, "device_name": "phone" });
    let first = invite().await;
    assert_eq!(
        post(&s, "signup", None, with("ana@example.com", &first))
            .await
            .status,
        201
    );
    let second = invite().await;
    let taken = post(&s, "signup", None, with("ana@example.com", &second)).await;
    assert_eq!((taken.status, taken.error()), (409, "email_taken"));
    let fresh = post(&s, "signup", None, with("bo@example.com", &second)).await;
    assert_eq!(fresh.status, 201, "{}", fresh.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn names_are_1_to_100_characters_after_trimming() {
    let s = open().await;
    let device = token_of(&signup(&s, "ana@example.com").await);
    let too_long = "é".repeat(101);
    let longest = "é".repeat(100);
    let bad_names = ["", "   ", too_long.as_str()];
    let signed = |name: &str| json!({ "email": "bo@example.com", "password": PASSWORD, "device_name": name });
    let logged = |name: &str| json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": name });
    let grant = post(&s, "pair", Some(&device), json!({})).await.body["grant"]
        .as_str()
        .unwrap()
        .to_string();
    let paired = |name: &str| json!({ "grant": grant, "device_name": name });
    let agent = |name: &str| json!({ "name": name, "scopes": ["account:read"] });
    for name in bad_names {
        for (path, token, body) in [
            ("signup", None, signed(name)),
            ("login", None, logged(name)),
            ("pair/redeem", None, paired(name)),
            ("tokens", Some(device.as_str()), agent(name)),
        ] {
            let a = post(&s, path, token, body).await;
            assert_eq!(
                (a.status, a.error()),
                (400, "name_invalid"),
                "{path} {name:?}"
            );
        }
    }
    // The refused redeem left the grant alone; refused signup made no account.
    assert!(
        s.db.account_by_email("bo@example.com")
            .await
            .unwrap()
            .is_none()
    );

    // Trimmed, stored; 100 characters is fine.
    let trimmed = post(&s, "signup", None, signed("  Pixel 8  ")).await;
    assert_eq!(trimmed.status, 201, "{}", trimmed.body);
    let list = get(&s, "sessions", Some(&token_of(&trimmed))).await;
    let names: Vec<&str> = list
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Pixel 8"]);
    assert_eq!(post(&s, "login", None, logged(&longest)).await.status, 200);
    assert_eq!(
        post(&s, "pair/redeem", None, paired(&longest)).await.status,
        200
    );
    assert_eq!(
        post(&s, "tokens", Some(&device), agent(&longest))
            .await
            .status,
        201
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn taskwarrior_switch_is_gone() {
    let s = open().await;
    let made = signup(&s, "ana@example.com").await;
    let device = token_of(&made);
    let client = Uuid::parse_str(made.body["client_id"].as_str().unwrap()).unwrap();

    let on = post(&s, "taskwarrior", Some(&device), json!({ "on": true })).await;
    assert_eq!(on.status, 404, "{}", on.body);
    // Nor is there a plain route to open: it answers as a signed-out sync.
    assert_eq!(
        add_version(&s.base, client, Uuid::nil()).await.status(),
        401
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn info_offers_push_with_the_vapid_key() {
    let dir = tempfile::tempdir().unwrap();
    let key_of = |info: &Answer| {
        assert_eq!(info.body["push"], json!(true));
        info.body["vapid_public_key"].as_str().unwrap().to_string()
    };
    let first = {
        let s = open_in(dir.path()).await;
        key_of(&get(&s, "info", None).await)
    };
    let bytes = common::b64url_decode(&first);
    assert_eq!((bytes.len(), bytes[0]), (65, 0x04));
    // The same key after a restart on the same data dir.
    let s = open_in(dir.path()).await;
    assert_eq!(key_of(&get(&s, "info", None).await), first);
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_session_drops_its_push_registration() {
    let s = open().await;
    let ep = Endpoint::start().await;
    let made = signup(&s, "ana@example.com").await;
    let device = token_of(&made);
    let client = Uuid::parse_str(made.body["client_id"].as_str().unwrap()).unwrap();
    let phone = token_of(&login(&s, "ana@example.com", PASSWORD).await);
    let laptop = token_of(&login(&s, "ana@example.com", PASSWORD).await);
    assert_eq!(s.register(&phone, &ep.url("ok-phone")).await, 204);
    assert_eq!(s.register(&laptop, &ep.url("ok-laptop")).await, 204);
    let account =
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .unwrap();
    let (phone_id, laptop_id) = (current_id(&s, &phone).await, current_id(&s, &laptop).await);
    assert_eq!(s.registered(account.id).await, vec![phone_id, laptop_id]);

    // Signing out, and being revoked from another device.
    let out = call(&s, reqwest::Method::POST, "logout", Some(&phone), None).await;
    assert_eq!(out.status, 204);
    assert_eq!(s.registered(account.id).await, vec![laptop_id]);
    let revoked = delete(&s, &format!("sessions/{laptop_id}"), &device).await;
    assert_eq!(revoked.status, 204);
    assert!(s.registered(account.id).await.is_empty());

    // The revoked laptop was told to sync once; the phone signed itself
    // out and got nothing. Uploads push neither.
    tokio::time::sleep(SETTLE).await;
    let up = add_version(&s.s(&device), client, Uuid::nil()).await;
    assert_eq!(up.status(), 200);
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-phone"), 0);
    assert_eq!(ep.count("ok-laptop"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_pushes_other_sessions_not_the_sender() {
    let s = open().await;
    let ep = Endpoint::start().await;
    let made = signup(&s, "ana@example.com").await;
    let a = token_of(&made);
    let client = Uuid::parse_str(made.body["client_id"].as_str().unwrap()).unwrap();
    let b = token_of(&login(&s, "ana@example.com", PASSWORD).await);
    assert_eq!(s.register(&a, &ep.url("ok-a")).await, 204);
    assert_eq!(s.register(&b, &ep.url("ok-b")).await, 204);
    // Another account's device must not hear about it.
    let other = token_of(&signup(&s, "bo@example.com").await);
    assert_eq!(s.register(&other, &ep.url("ok-other")).await, 204);

    let up = add_version(&s.s(&a), client, Uuid::nil()).await;
    assert_eq!(up.status(), 200);
    ep.wait_for("ok-b", 1).await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(ep.count("ok-b"), 1);
    assert_eq!(ep.count("ok-a"), 0);
    assert_eq!(ep.count("ok-other"), 0);

    // Registration needs a session.
    let anonymous = reqwest::Client::new()
        .post(format!("{}/push/register", s.base))
        .header("Content-Type", "application/json")
        .body(json!({ "transport": "unifiedpush", "endpoint": ep.url("ok-x") }).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(anonymous.status(), 401);
    assert_eq!(s.register("no-such-token", &ep.url("ok-x")).await, 401);
}

/// Whether the sync database has versions for `client` (a second handle on
/// the server's file).
async fn has_versions(dir: &Path, client: Uuid) -> bool {
    let storage = SyncStorage::open(dir).unwrap();
    tokio::task::spawn_blocking(move || storage.has_versions(client))
        .await
        .unwrap()
        .unwrap()
}

async fn open_in(dir: &Path) -> TestServer {
    TestServer::start_in(dir, |c| c.signup = SignupMode::Open).await
}

fn uuid_of(a: &Answer, key: &str) -> Uuid {
    Uuid::parse_str(a.body[key].as_str().unwrap()).unwrap()
}

async fn synced_engine(client: Uuid, url: &str) -> Engine {
    let e = Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })
        .await
        .unwrap();
    e.exec(Command::AddTask(new_task("one"))).await.unwrap();
    let key = PlainClient {
        client_id: client,
        ..PlainClient::new(url)
    };
    e.sync(key.config(false)).await.unwrap();
    e
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_removes_data_and_sessions() {
    let dir = TempDir::new().unwrap();
    let s = open_in(dir.path()).await;
    let made = signup(&s, "ana@example.com").await;
    let device = token_of(&made);
    let client = uuid_of(&made, "client_id");
    let agent = token(&s, &device, &["account:read", "tokens:write"]).await;
    let other = token_of(&login(&s, "ana@example.com", PASSWORD).await);
    synced_engine(client, &s.s(&device)).await;
    assert!(has_versions(dir.path(), client).await);

    let by_token = post(&s, "delete", Some(&agent), json!({ "password": PASSWORD })).await;
    assert_eq!(
        (by_token.status, by_token.error()),
        (403, "device_required")
    );
    let wrong = post(&s, "delete", Some(&device), json!({ "password": "nope" })).await;
    assert_eq!((wrong.status, wrong.error()), (401, "wrong_password"));
    assert_eq!(get(&s, "me", Some(&device)).await.status, 200);
    assert!(has_versions(dir.path(), client).await);

    let gone = post(&s, "delete", Some(&device), json!({ "password": PASSWORD })).await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    for t in [&device, &agent, &other] {
        assert_eq!(get(&s, "me", Some(t)).await.status, 401);
    }
    let again = login(&s, "ana@example.com", PASSWORD).await;
    assert_eq!((again.status, again.error()), (401, "wrong_credentials"));
    assert!(!has_versions(dir.path(), client).await);
    assert_eq!(signup(&s, "ana@example.com").await.status, 201);
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_during_rotation_purges_both() {
    let dir = TempDir::new().unwrap();
    let s = open_in(dir.path()).await;
    let made = signup(&s, "ana@example.com").await;
    let device = token_of(&made);
    let client = uuid_of(&made, "client_id");
    let url = s.s(&device);
    let e = synced_engine(client, &url).await;
    let begun = post(
        &s,
        "rotate/begin",
        Some(&device),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(begun.status, 200, "{}", begun.body);
    let pending = uuid_of(&begun, "pending_client_id");
    let key = PlainClient {
        client_id: pending,
        ..PlainClient::new(&url)
    };
    e.upload_to_server(key.config(false)).await.unwrap();
    assert!(has_versions(dir.path(), client).await);
    assert!(has_versions(dir.path(), pending).await);

    let gone = post(&s, "delete", Some(&device), json!({ "password": PASSWORD })).await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    assert!(!has_versions(dir.path(), client).await);
    assert!(!has_versions(dir.path(), pending).await);
    assert!(s.db.account_by_client_id(client).await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_purge_is_retried_by_the_sweeper() {
    let dir = TempDir::new().unwrap();
    let s = open_in(dir.path()).await;
    let made = signup(&s, "ana@example.com").await;
    let device = token_of(&made);
    let client = uuid_of(&made, "client_id");
    let resp = add_version(&s.s(&device), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    assert!(has_versions(dir.path(), client).await);

    // The purge fails once: the delete still answers 204 and the account is
    // gone, with the client id noted for the sweeper.
    s.service.fail_next_purges(1);
    let gone = post(&s, "delete", Some(&device), json!({ "password": PASSWORD })).await;
    assert_eq!(gone.status, 204, "{}", gone.body);
    assert!(s.db.account_by_client_id(client).await.unwrap().is_none());
    assert!(has_versions(dir.path(), client).await);
    assert_eq!(s.db.pending_purges().await.unwrap(), vec![client]);

    s.service.sweep().await;
    assert!(!has_versions(dir.path(), client).await);
    assert!(s.db.pending_purges().await.unwrap().is_empty());
}

/// A device signed up with one version stored under its client id, and a
/// rotation begun with data uploaded to the pending id. Returns the account's
/// token, its old client id and the pending one.
async fn rotation_with_data(s: &TestServer, dir: &Path) -> (String, Uuid, Uuid) {
    let made = signup(s, "ana@example.com").await;
    let device = token_of(&made);
    let client = uuid_of(&made, "client_id");
    let url = s.s(&device);
    let e = synced_engine(client, &url).await;
    let begun = post(
        s,
        "rotate/begin",
        Some(&device),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(begun.status, 200, "{}", begun.body);
    let pending = uuid_of(&begun, "pending_client_id");
    let key = PlainClient {
        client_id: pending,
        ..PlainClient::new(&url)
    };
    e.upload_to_server(key.config(false)).await.unwrap();
    assert!(has_versions(dir, client).await);
    assert!(has_versions(dir, pending).await);
    (device, client, pending)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_purge_after_a_rotation_commit_is_retried_by_the_sweeper() {
    let dir = TempDir::new().unwrap();
    let s = open_in(dir.path()).await;
    let (device, old, pending) = rotation_with_data(&s, dir.path()).await;

    // The old id's purge fails once: the commit still succeeds, and the old
    // id is noted for the sweeper.
    s.service.fail_next_purges(1);
    let done = post(
        &s,
        "rotate/commit",
        Some(&device),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(uuid_of(&done, "client_id"), pending);
    assert!(has_versions(dir.path(), old).await);
    assert!(has_versions(dir.path(), pending).await);
    assert_eq!(s.db.pending_purges().await.unwrap(), vec![old]);

    s.service.sweep().await;
    assert!(!has_versions(dir.path(), old).await);
    assert!(has_versions(dir.path(), pending).await);
    assert!(s.db.pending_purges().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_purge_after_a_rotation_abort_is_retried_by_the_sweeper() {
    let dir = TempDir::new().unwrap();
    let s = open_in(dir.path()).await;
    let (device, old, pending) = rotation_with_data(&s, dir.path()).await;

    // The pending id's purge fails once: the abort still answers 204, and the
    // pending id is noted for the sweeper.
    s.service.fail_next_purges(1);
    let aborted = post(
        &s,
        "rotate/abort",
        Some(&device),
        json!({ "password": PASSWORD }),
    )
    .await;
    assert_eq!(aborted.status, 204, "{}", aborted.body);
    assert!(has_versions(dir.path(), pending).await);
    assert!(has_versions(dir.path(), old).await);
    assert_eq!(s.db.pending_purges().await.unwrap(), vec![pending]);

    s.service.sweep().await;
    assert!(!has_versions(dir.path(), pending).await);
    assert!(has_versions(dir.path(), old).await);
    assert!(s.db.pending_purges().await.unwrap().is_empty());
}

/// `AccountApi::push_register` / `push_unregister` against the server: a
/// registered session gets a decryptable push when another session uploads,
/// and none after unregistering.
#[tokio::test]
async fn core_push_register_round_trip() {
    let server = TestServer::start(|_| {}).await;
    let endpoint = Endpoint::start().await;
    let client = Uuid::new_v4();
    let account = server.account(client).await;
    let (_, a) = server.session(&account).await;
    let (_, b) = server.session(&account).await;
    let api = AccountApi::new(
        ServerUrl::parse(&server.base).unwrap(),
        ReqwestHttp::new().unwrap(),
    );
    let session = Session::new(b.clone()).unwrap();

    let receiver = Receiver::new();
    api.push_register(
        &session,
        &endpoint.url("dev"),
        &receiver.p256dh(),
        &receiver.auth(),
    )
    .await
    .unwrap();
    assert_eq!(server.registered(account.id).await.len(), 1);

    let resp = add_version(&server.s(&a), client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    let first = common::version_id(&resp);
    endpoint.wait_for("dev", 1).await;
    assert_eq!(
        endpoint.hits("dev")[0].decrypt(receiver),
        PUSH_BODY.as_bytes()
    );

    api.push_unregister(&session).await.unwrap();
    assert!(server.registered(account.id).await.is_empty());
    let resp = add_version(&server.s(&a), client, first).await;
    assert_eq!(resp.status(), 200);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(endpoint.count("dev"), 1);

    // Bad keys are the server's 400.
    let err = api
        .push_register(&session, &endpoint.url("dev"), "nope", "nope")
        .await
        .unwrap_err();
    assert!(
        matches!(err, velvet_core::VelvetError::Account { status: 400, .. }),
        "{err:?}"
    );
}
