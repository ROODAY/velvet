//! Pairing grants: a signed-in device sets up another device.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::TestServer;
use prio_server::mail::MemoryMailer;
use prio_server::{Config, ManualClock, PrioServer, SignupMode};
use serde_json::{Value, json};

const PASSWORD: &str = "correct horse";

struct Answer {
    status: u16,
    body: Value,
    retry_after: Option<String>,
}

impl Answer {
    fn error(&self) -> &str {
        self.body["error"].as_str().unwrap_or("")
    }
    fn text(&self, key: &str) -> String {
        self.body[key].as_str().unwrap().to_string()
    }
}

async fn post(server: &TestServer, path: &str, token: Option<&str>, body: Value) -> Answer {
    let mut req = reqwest::Client::new()
        .post(format!("{}/account/api/{path}", server.base))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = resp.bytes().await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Answer {
        status,
        body,
        retry_after,
    }
}

async fn get(server: &TestServer, path: &str, token: &str) -> Answer {
    let resp = reqwest::Client::new()
        .get(format!("{}/account/api/{path}", server.base))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let body = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap_or(Value::Null);
    Answer {
        status,
        body,
        retry_after: None,
    }
}

async fn start() -> (TestServer, Arc<ManualClock>, String) {
    start_with(|_| {}).await
}

async fn start_with(tweak: impl FnOnce(&mut Config)) -> (TestServer, Arc<ManualClock>, String) {
    let clock = Arc::new(ManualClock::default());
    let c = clock.clone();
    let server = TestServer::start_with(
        |cfg: &mut Config| {
            cfg.allow_any_client = false;
            cfg.signup = SignupMode::Open;
            tweak(cfg);
        },
        move |cfg| PrioServer::with_mailer(cfg, Arc::new(MemoryMailer::default()), c).unwrap(),
    )
    .await;
    let up = post(
        &server,
        "signup",
        None,
        json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "phone" }),
    )
    .await;
    assert_eq!(up.status, 201, "{}", up.body);
    let token = up.text("token");
    (server, clock, token)
}

#[tokio::test]
async fn a_grant_signs_in_a_new_device_once() {
    let (server, _clock, phone) = start().await;
    let made = post(&server, "pair", Some(&phone), json!({})).await;
    assert_eq!(made.status, 201, "{}", made.body);
    let grant = made.text("grant");
    assert!(made.body["expires_ms"].as_i64().unwrap() > 0);

    let redeem = json!({ "grant": grant, "device_name": "laptop" });
    let device = post(&server, "pair/redeem", None, redeem.clone()).await;
    assert_eq!(device.status, 200, "{}", device.body);
    let me = get(&server, "me", &device.text("token")).await;
    assert_eq!(me.status, 200, "{}", me.body);
    let first = get(&server, "me", &phone).await;
    assert_eq!(device.text("client_id"), first.text("client_id"));
    assert_eq!(device.body["key_format"], first.body["key_format"]);

    let again = post(&server, "pair/redeem", None, redeem).await;
    assert_eq!((again.status, again.error()), (400, "grant_invalid"));
    let unknown = post(
        &server,
        "pair/redeem",
        None,
        json!({ "grant": "nope", "device_name": "x" }),
    )
    .await;
    assert_eq!((unknown.status, unknown.error()), (400, "grant_invalid"));
}

#[tokio::test]
async fn grants_expire_after_ten_minutes() {
    let (server, clock, phone) = start().await;
    let made = post(&server, "pair", Some(&phone), json!({})).await;
    let grant = made.text("grant");
    clock.advance(Duration::from_secs(10 * 60 + 1));
    let late = post(
        &server,
        "pair/redeem",
        None,
        json!({ "grant": grant, "device_name": "laptop" }),
    )
    .await;
    assert_eq!((late.status, late.error()), (400, "grant_invalid"));
}

#[tokio::test]
async fn a_token_without_pair_scope_cannot_make_grants() {
    let (server, _clock, phone) = start().await;
    let made = post(
        &server,
        "tokens",
        Some(&phone),
        json!({ "name": "agent", "scopes": ["sync"] }),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let no = post(&server, "pair", Some(&made.text("token")), json!({})).await;
    assert_eq!((no.status, no.error()), (403, "missing_scope"));
    let with = post(
        &server,
        "tokens",
        Some(&phone),
        json!({ "name": "pairer", "scopes": ["pair"] }),
    )
    .await;
    let yes = post(&server, "pair", Some(&with.text("token")), json!({})).await;
    assert_eq!(yes.status, 201, "{}", yes.body);
}

#[tokio::test]
async fn a_grant_dies_with_the_session_that_made_it() {
    let (server, _clock, phone) = start().await;
    let grant = post(&server, "pair", Some(&phone), json!({}))
        .await
        .text("grant");
    let out = post(&server, "logout", Some(&phone), json!({})).await;
    assert_eq!(out.status, 204);
    let late = post(
        &server,
        "pair/redeem",
        None,
        json!({ "grant": grant, "device_name": "laptop" }),
    )
    .await;
    assert_eq!((late.status, late.error()), (400, "grant_invalid"));
}

#[tokio::test]
async fn redeeming_for_a_disabled_account_is_refused() {
    let (server, _clock, phone) = start().await;
    let grant = post(&server, "pair", Some(&phone), json!({}))
        .await
        .text("grant");
    let account = server
        .db
        .account_by_email("ana@example.com")
        .await
        .unwrap()
        .unwrap();
    assert!(server.db.set_disabled(account.id, true).await.unwrap());
    let off = post(
        &server,
        "pair/redeem",
        None,
        json!({ "grant": grant, "device_name": "laptop" }),
    )
    .await;
    assert_eq!((off.status, off.error()), (403, "account_disabled"));
}

#[tokio::test]
async fn failed_redemptions_count_toward_the_rate_limit() {
    let (server, _clock, phone) = start_with(|c| c.limits.rate_pair_per_min = 3).await;
    let grant = post(&server, "pair", Some(&phone), json!({}))
        .await
        .text("grant");
    for _ in 0..3 {
        let bad = post(
            &server,
            "pair/redeem",
            None,
            json!({ "grant": "guess", "device_name": "x" }),
        )
        .await;
        assert_eq!((bad.status, bad.error()), (400, "grant_invalid"));
    }
    // Even the right grant is refused once the guesses used the budget.
    let limited = post(
        &server,
        "pair/redeem",
        None,
        json!({ "grant": grant, "device_name": "laptop" }),
    )
    .await;
    assert_eq!((limited.status, limited.error()), (429, "rate_limited"));
    assert_eq!(limited.retry_after.as_deref(), Some("60"));
}
