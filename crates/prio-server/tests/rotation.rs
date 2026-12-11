//! Key rotation: `rotate/begin`, `rotate/commit` and `rotate/abort` move an
//! account to a new client id; the old id is write-blocked meanwhile and
//! purged at commit.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{Endpoint, SEGMENT, TestServer, add_version, version_id};
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::test_support::{Account as Key, today};
use prio_core::views::list_view;
use prio_core::{ListKey, NewTask};
use prio_server::accounts::db::{Account, Session, SessionKind};
use prio_server::accounts::scopes::Scopes;
use prio_server::mail::MemoryMailer;
use prio_server::sync::storage::SyncStorage;
use prio_server::{Config, ManualClock, PrioServer, SignupMode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

const PASSWORD: &str = "correct horse";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

async fn start_in(dir: &Path) -> TestServer {
    TestServer::start_in(dir, |c| {
        c.allow_any_client = false;
        c.signup = SignupMode::Open;
    })
    .await
}

struct Answer {
    status: u16,
    body: Value,
}

impl Answer {
    fn error(&self) -> &str {
        self.body["error"].as_str().unwrap_or("")
    }
    fn text(&self, key: &str) -> String {
        self.body[key].as_str().unwrap().to_string()
    }
    fn uuid(&self, key: &str) -> Uuid {
        Uuid::parse_str(&self.text(key)).unwrap()
    }
}

async fn answer(resp: reqwest::Response) -> Answer {
    let status = resp.status().as_u16();
    let body = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap_or(Value::Null);
    Answer { status, body }
}

async fn post(server: &TestServer, path: &str, token: Option<&str>, body: Value) -> Answer {
    let mut req = reqwest::Client::new()
        .post(format!("{}/account/api/{path}", server.base))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    answer(req.send().await.unwrap()).await
}

async fn get(server: &TestServer, path: &str, token: &str) -> Answer {
    let resp = reqwest::Client::new()
        .get(format!("{}/account/api/{path}", server.base))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    answer(resp).await
}

/// Signs `email` up: its device token and client id.
async fn signup(server: &TestServer, email: &str) -> (String, Uuid) {
    let made = post(
        server,
        "signup",
        None,
        json!({ "email": email, "password": PASSWORD, "device_name": "phone" }),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.body);
    (made.text("token"), made.uuid("client_id"))
}

async fn login(server: &TestServer, email: &str) -> String {
    let made = post(
        server,
        "login",
        None,
        json!({ "email": email, "password": PASSWORD, "device_name": "laptop" }),
    )
    .await;
    assert_eq!(made.status, 200, "{}", made.body);
    made.text("token")
}

async fn rotate(server: &TestServer, step: &str, token: &str) -> Answer {
    post(
        server,
        &format!("rotate/{step}"),
        Some(token),
        json!({ "password": PASSWORD }),
    )
    .await
}

/// `rotate/begin`: the pending client id.
async fn begin(server: &TestServer, token: &str) -> Uuid {
    let begun = rotate(server, "begin", token).await;
    assert_eq!(begun.status, 200, "{}", begun.body);
    begun.uuid("pending_client_id")
}

/// An add-version on the session route: status and error code.
async fn sync(server: &TestServer, token: &str, client: Uuid, parent: Uuid) -> (u16, String) {
    let a = answer(add_version(&server.s(token), client, parent).await).await;
    (a.status, a.error().to_string())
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

/// A fresh key for `client`, synced through `url`.
fn key(client: Uuid, url: &str) -> Key {
    Key {
        client_id: client,
        ..Key::new(url)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rotation_end_to_end() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token_a, old) = signup(&s, "ana@example.com").await;
    let token_b = login(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(old).await.unwrap().unwrap();
    let push = Endpoint::start().await;
    assert_eq!(s.register(&token_b, &push.url("b")).await, 204);
    let on = post(&s, "taskwarrior", Some(&token_a), json!({ "on": true })).await;
    assert_eq!(on.status, 200, "{}", on.body);

    // Device A syncs under the old key; B sees it.
    let old_key = key(old, &s.s(&token_a));
    let a = engine().await;
    a.exec(Command::AddTask(new_task("one"))).await.unwrap();
    a.sync(old_key.config(false)).await.unwrap();
    let b = engine().await;
    b.sync(
        Key {
            url: s.s(&token_b),
            ..old_key.clone()
        }
        .config(false),
    )
    .await
    .unwrap();
    assert_eq!(titles(&b), ["one"]);

    // A rotates: everything again under the pending id, through its session.
    let pending = begin(&s, &token_a).await;
    assert_ne!(pending, old);
    let new_key = Key {
        client_id: pending,
        ..Key::new(&s.s(&token_a))
    };
    a.upload_to_server(new_key.config(false)).await.unwrap();
    let committed = rotate(&s, "commit", &token_a).await;
    assert_eq!(committed.status, 200, "{}", committed.body);
    assert_eq!(committed.uuid("client_id"), pending);
    assert_eq!(committed.body["key_format"], json!(2));

    // The old id's data is gone; the new one's is there.
    assert!(!has_versions(dir.path(), old).await);
    assert!(has_versions(dir.path(), pending).await);

    // B is signed out, and its push registration is gone.
    assert_eq!(
        sync(&s, &token_b, old, Uuid::nil()).await,
        (401, "signed_out".into())
    );
    assert_eq!(get(&s, "me", &token_b).await.status, 401);
    assert!(s.registered(account.id).await.is_empty());

    // The account: new id, key format 2, Taskwarrior off.
    let me = get(&s, "me", &token_a).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.uuid("client_id"), pending);
    assert_eq!(me.body["key_format"], json!(2));
    assert_eq!(me.body["allow_taskwarrior"], json!(false));
    let plain = answer(add_version(&s.base, old, Uuid::nil()).await).await;
    assert_eq!((plain.status, plain.error()), (401, "sign_in_required"));

    // A new device signs in and syncs with the new key.
    let token_c = login(&s, "ana@example.com").await;
    let c = engine().await;
    c.sync(
        Key {
            url: s.s(&token_c),
            ..new_key.clone()
        }
        .config(false),
    )
    .await
    .unwrap();
    assert_eq!(titles(&c), ["one"]);
    // And A keeps syncing under it.
    a.exec(Command::AddTask(new_task("two"))).await.unwrap();
    a.sync(new_key.config(false)).await.unwrap();
    c.sync(
        Key {
            url: s.s(&token_c),
            ..new_key
        }
        .config(false),
    )
    .await
    .unwrap();
    assert_eq!(titles(&c), ["one", "two"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn commit_before_upload_is_409() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;

    let none = rotate(&s, "commit", &token).await;
    assert_eq!((none.status, none.error()), (409, "no_rotation"));

    let wrong = post(
        &s,
        "rotate/begin",
        Some(&token),
        json!({ "password": "not the password" }),
    )
    .await;
    assert_eq!((wrong.status, wrong.error()), (401, "wrong_password"));

    let pending = begin(&s, &token).await;
    let early = rotate(&s, "commit", &token).await;
    assert_eq!((early.status, early.error()), (409, "rotation_incomplete"));
    // Nothing changed: still pending, the old id still the account's.
    let me = get(&s, "me", &token).await;
    assert_eq!(me.uuid("client_id"), old);
    assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);

    // Only the session that began it commits.
    let other = login(&s, "ana@example.com").await;
    let theirs = rotate(&s, "commit", &other).await;
    assert_eq!((theirs.status, theirs.error()), (409, "no_rotation"));
    assert_eq!(rotate(&s, "commit", &token).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn second_begin_replaces_the_first() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;
    assert_eq!(sync(&s, &token, old, Uuid::nil()).await.0, 200);

    let first = begin(&s, &token).await;
    assert_eq!(sync(&s, &token, first, Uuid::nil()).await.0, 200);
    assert!(has_versions(dir.path(), first).await);

    let second = begin(&s, &token).await;
    assert_ne!(second, first);
    assert!(!has_versions(dir.path(), first).await);
    assert_eq!(
        sync(&s, &token, first, Uuid::nil()).await,
        (403, "wrong_client".into())
    );
    assert_eq!(sync(&s, &token, second, Uuid::nil()).await.0, 200);
    // The old id's data is untouched until commit.
    assert!(has_versions(dir.path(), old).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn abort_purges_the_pending_data() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;
    let v = version_id(&add_version(&s.s(&token), old, Uuid::nil()).await);
    let pending = begin(&s, &token).await;
    assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);

    let aborted = rotate(&s, "abort", &token).await;
    assert_eq!(aborted.status, 204, "{}", aborted.body);
    assert!(!has_versions(dir.path(), pending).await);
    assert!(has_versions(dir.path(), old).await);
    assert_eq!(
        sync(&s, &token, pending, Uuid::nil()).await,
        (403, "wrong_client".into())
    );
    // The old id takes writes again; nothing to commit.
    assert_eq!(sync(&s, &token, old, v).await.0, 200);
    let none = rotate(&s, "commit", &token).await;
    assert_eq!((none.status, none.error()), (409, "no_rotation"));
}

#[tokio::test(flavor = "multi_thread")]
async fn rotation_survives_restart() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;
    let v = version_id(&add_version(&s.s(&token), old, Uuid::nil()).await);
    let pending = begin(&s, &token).await;
    drop(s);

    let s = start_in(dir.path()).await;
    assert_eq!(
        sync(&s, &token, old, v).await,
        (423, "rotation_in_progress".into())
    );
    // The rotation carries on where it was.
    assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);
    let committed = rotate(&s, "commit", &token).await;
    assert_eq!(committed.status, 200, "{}", committed.body);
    assert!(!has_versions(dir.path(), old).await);
}

// ---- writes racing the rotation ----

/// A device session for the account, last used at 0, so the gate's first
/// touch shows it has let a request through.
async fn untouched_session(s: &TestServer, account: &Account) -> (Session, String) {
    s.db.create_session(
        account.id,
        SessionKind::Device,
        "slow",
        Scopes::ALL,
        None,
        0,
    )
    .await
    .unwrap()
}

/// An add-version whose body is only partly sent: the gate has passed it,
/// the handler waits for the rest.
struct SlowWrite {
    stream: TcpStream,
    rest: &'static [u8],
}

const BODY: &[u8] = b"opaque segment";

impl SlowWrite {
    async fn start(
        s: &TestServer,
        session: &Session,
        token: &str,
        client: Uuid,
        parent: Uuid,
    ) -> SlowWrite {
        let url = s.s(token);
        let (host, path) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let mut stream = TcpStream::connect(host).await.unwrap();
        let head = format!(
            "POST /{path}/v1/client/add-version/{parent} HTTP/1.1\r\nHost: {host}\r\n\
             X-Client-Id: {client}\r\nContent-Type: {SEGMENT}\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            BODY.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&BODY[..3]).await.unwrap();
        stream.flush().await.unwrap();
        // Wait until the gate has let it through.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let sessions = s.db.sessions(session.account_id).await.unwrap();
            if sessions
                .iter()
                .any(|x| x.id == session.id && x.last_used_ms > 0)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the gate never passed it"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        SlowWrite {
            stream,
            rest: &BODY[3..],
        }
    }

    /// Sends the rest of the body: the response's status and error code.
    async fn finish(mut self) -> (u16, String) {
        self.stream.write_all(self.rest).await.unwrap();
        let mut resp = Vec::new();
        self.stream.read_to_end(&mut resp).await.unwrap();
        let resp = String::from_utf8_lossy(&resp);
        let status: u16 = resp.split(' ').nth(1).unwrap().parse().unwrap();
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
        let code = serde_json::from_str::<Value>(body)
            .ok()
            .and_then(|v| v["error"].as_str().map(String::from))
            .unwrap_or_default();
        (status, code)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_that_passed_the_gate_earlier_never_land_on_the_old_id() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(old).await.unwrap().unwrap();
    let v = version_id(&add_version(&s.s(&token), old, Uuid::nil()).await);

    // Two writes to the old id pass the gate before the rotation begins.
    let (one, one_token) = untouched_session(&s, &account).await;
    let (two, two_token) = untouched_session(&s, &account).await;
    let before_begin = SlowWrite::start(&s, &one, &one_token, old, v).await;
    let before_commit = SlowWrite::start(&s, &two, &two_token, old, Uuid::nil()).await;

    // The first lands while the rotation is pending: write-blocked.
    let pending = begin(&s, &token).await;
    assert_eq!(
        before_begin.finish().await,
        (423, "rotation_in_progress".into())
    );

    // The second lands after commit purged the old id: refused, and the old
    // id stays empty (it would otherwise be created again).
    assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);
    assert_eq!(rotate(&s, "commit", &token).await.status, 200);
    assert_eq!(before_commit.finish().await, (403, "wrong_client".into()));
    assert!(!has_versions(dir.path(), old).await);
}

// ---- the sweeper ----

#[tokio::test(flavor = "multi_thread")]
async fn the_sweeper_purges_a_pending_rotation_of_an_account_it_removes() {
    let dir = TempDir::new().unwrap();
    // SMTP on, confirmation off: the account can rotate unconfirmed.
    let server = |confirm: bool, clock: Arc<ManualClock>| {
        let mailer = Arc::new(MemoryMailer::default());
        let tweak = move |cfg: &mut Config| {
            cfg.allow_any_client = false;
            cfg.signup = SignupMode::Open;
            cfg.smtp_url = Some("smtp://localhost:2525".into());
            cfg.smtp_from = Some("Prio <prio@example.com>".into());
            cfg.limits.require_email_confirmation = confirm;
        };
        let build = move |cfg| PrioServer::with_mailer(cfg, mailer, clock).unwrap();
        TestServer::start_built(dir.path(), tweak, build)
    };
    let before = server(false, Arc::default()).await;
    let (token, client) = signup(&before, "bo@example.com").await;
    let pending = begin(&before, &token).await;
    assert_eq!(sync(&before, &token, pending, Uuid::nil()).await.0, 200);
    assert!(!has_versions(dir.path(), client).await);

    // Confirmation is turned on; a week later the account is swept.
    let clock = Arc::new(ManualClock::default());
    let after = server(true, clock.clone()).await;
    clock.advance(DAY * 8);
    after.service.sweep().await;
    assert!(
        after
            .db
            .account_by_email("bo@example.com")
            .await
            .unwrap()
            .is_none()
    );
    assert!(!has_versions(dir.path(), pending).await);
}
