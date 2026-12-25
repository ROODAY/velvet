//! Key rotation: `rotate/begin`, `rotate/commit` and `rotate/abort` move an
//! account to a new client id; the old id is write-blocked meanwhile and
//! purged at commit.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::{Endpoint, SEGMENT, TestServer, add_version, now_ms, version_id};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::test_support::{PlainClient, today};
use velvet_core::views::list_view;
use velvet_core::{ListKey, NewTask};
use velvet_server::accounts::db::{Account, EmailPurpose, Session, SessionKind};
use velvet_server::accounts::scopes::Scopes;
use velvet_server::mail::MemoryMailer;
use velvet_server::sync::storage::SyncStorage;
use velvet_server::{Config, ManualClock, SignupMode, VelvetServer};

const PASSWORD: &str = "correct horse";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

async fn start_in(dir: &Path) -> TestServer {
    TestServer::start_in(dir, |c| {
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

/// A fresh key for `client`, synced through `url`.
fn key(client: Uuid, url: &str) -> PlainClient {
    PlainClient {
        client_id: client,
        ..PlainClient::new(url)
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

    // Device A syncs under the old key; B sees it.
    let old_key = key(old, &s.s(&token_a));
    let a = engine().await;
    a.exec(Command::AddTask(new_task("one"))).await.unwrap();
    a.sync(old_key.config(false)).await.unwrap();
    let b = engine().await;
    b.sync(
        PlainClient {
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
    let new_key = PlainClient {
        client_id: pending,
        ..PlainClient::new(&s.s(&token_a))
    };
    a.upload_to_server(new_key.config(false)).await.unwrap();
    let committed = rotate(&s, "commit", &token_a).await;
    assert_eq!(committed.status, 200, "{}", committed.body);
    assert_eq!(committed.uuid("client_id"), pending);
    assert_eq!(committed.body["key_format"], json!(2));

    // The old id's data is gone; the new one's is there.
    assert!(!has_versions(dir.path(), old).await);
    assert!(has_versions(dir.path(), pending).await);
    assert!(s.db.pending_purges().await.unwrap().is_empty());

    // B is signed out, and its push registration is gone.
    assert_eq!(
        sync(&s, &token_b, old, Uuid::nil()).await,
        (401, "signed_out".into())
    );
    assert_eq!(get(&s, "me", &token_b).await.status, 401);
    assert!(s.registered(account.id).await.is_empty());

    // The account: new id, key format 2.
    let me = get(&s, "me", &token_a).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.uuid("client_id"), pending);
    assert_eq!(me.body["key_format"], json!(2));

    // A new device signs in and syncs with the new key.
    let token_c = login(&s, "ana@example.com").await;
    let c = engine().await;
    c.sync(
        PlainClient {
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
        PlainClient {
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
async fn me_and_login_answer_the_accounts_uid() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let made = post(
        &s,
        "signup",
        None,
        json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "phone" }),
    )
    .await;
    assert_eq!(made.status, 201, "{}", made.body);
    let (token, old, uid) = (made.text("token"), made.uuid("client_id"), made.uuid("uid"));
    assert_eq!(uid.get_version_num(), 4);

    let me = get(&s, "me", &token).await;
    assert_eq!(me.uuid("uid"), uid);
    let login = post(
        &s,
        "login",
        None,
        json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "laptop" }),
    )
    .await;
    assert_eq!(login.uuid("uid"), uid);
    let grant = post(&s, "pair", Some(&token), json!({})).await;
    assert_eq!(grant.status, 201, "{}", grant.body);
    let redeemed = post(
        &s,
        "pair/redeem",
        None,
        json!({ "grant": grant.text("grant"), "device_name": "tablet" }),
    )
    .await;
    assert_eq!(redeemed.status, 200, "{}", redeemed.body);
    assert_eq!(redeemed.uuid("uid"), uid);

    // A rotation changes the client id, not the uid.
    let pending = begin(&s, &token).await;
    assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);
    assert_eq!(rotate(&s, "commit", &token).await.status, 200);
    let after = get(&s, "me", &token).await;
    assert_eq!(after.uuid("client_id"), pending);
    assert_ne!(pending, old);
    assert_eq!(after.uuid("uid"), uid);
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

/// A request whose body is only partly sent: the gate (or the account
/// API's session check) has passed it, the handler waits for the rest.
struct SlowWrite {
    stream: TcpStream,
    rest: Vec<u8>,
}

const BODY: &[u8] = b"opaque segment";

impl SlowWrite {
    /// An add-version on the session route.
    async fn start(
        s: &TestServer,
        session: &Session,
        token: &str,
        client: Uuid,
        parent: Uuid,
    ) -> SlowWrite {
        let url = s.s(token);
        let path = url.split_once("//").unwrap().1.split_once('/').unwrap().1;
        let head = format!(
            "POST /{path}/v1/client/add-version/{parent} HTTP/1.1\r\n\
             X-Client-Id: {client}\r\nContent-Type: {SEGMENT}\r\n"
        );
        SlowWrite::open(s, session, head, BODY.to_vec()).await
    }

    /// An account API call with `token`, `{"password": ...}` as its body.
    async fn account_call(s: &TestServer, session: &Session, token: &str, path: &str) -> SlowWrite {
        let base = s.base.split_once("//").unwrap().1;
        let prefix = base.find('/').map_or("", |at| &base[at..]);
        let head = format!(
            "POST {prefix}/account/api/{path} HTTP/1.1\r\n\
             Authorization: Bearer {token}\r\nContent-Type: application/json\r\n"
        );
        let body = json!({ "password": PASSWORD }).to_string().into_bytes();
        SlowWrite::open(s, session, head, body).await
    }

    /// Sends `head` and the start of `body`, then waits until `session` was
    /// used (its `last_used_ms` moved), which shows the request got past
    /// the session check.
    async fn open(s: &TestServer, session: &Session, head: String, body: Vec<u8>) -> SlowWrite {
        let used = |sessions: &[Session]| {
            sessions
                .iter()
                .find(|x| x.id == session.id)
                .map(|x| x.last_used_ms)
        };
        let before = used(&s.db.sessions(session.account_id).await.unwrap()).unwrap();
        let host = s
            .base
            .split_once("//")
            .unwrap()
            .1
            .split('/')
            .next()
            .unwrap();
        let mut stream = TcpStream::connect(host).await.unwrap();
        let head = format!(
            "{head}Host: {host}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&body[..3]).await.unwrap();
        stream.flush().await.unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let sessions = s.db.sessions(session.account_id).await.unwrap();
            if used(&sessions).is_some_and(|at| at > before) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the session check never passed it"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        SlowWrite {
            stream,
            rest: body[3..].to_vec(),
        }
    }

    /// Sends the rest of the body: the response's status and error code.
    async fn finish(mut self) -> (u16, String) {
        self.stream.write_all(&self.rest).await.unwrap();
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

    // The second lands after commit purged the old id (and revoked its
    // session): refused, and the old id stays empty (it would otherwise be
    // created again).
    assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);
    assert_eq!(rotate(&s, "commit", &token).await.status, 200);
    assert_eq!(before_commit.finish().await, (401, "signed_out".into()));
    assert!(!has_versions(dir.path(), old).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_that_passed_the_gate_does_not_land_after_disable_or_revoke() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (_, client) = signup(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(client).await.unwrap().unwrap();

    let (revoked, revoked_token) = untouched_session(&s, &account).await;
    let write = SlowWrite::start(&s, &revoked, &revoked_token, client, Uuid::nil()).await;
    s.db.revoke_session(revoked.id).await.unwrap();
    assert_eq!(write.finish().await, (401, "signed_out".into()));
    assert!(!has_versions(dir.path(), client).await);

    let (slow, slow_token) = untouched_session(&s, &account).await;
    let write = SlowWrite::start(&s, &slow, &slow_token, client, Uuid::nil()).await;
    s.db.set_disabled(account.id, true).await.unwrap();
    assert_eq!(write.finish().await, (403, "account_disabled".into()));
    assert!(!has_versions(dir.path(), client).await);
}

/// A server whose clock the test moves (to make a session's use show again).
async fn start_with_clock(dir: &Path, clock: Arc<ManualClock>) -> TestServer {
    let tweak = |c: &mut Config| {
        c.signup = SignupMode::Open;
    };
    let build = move |cfg| {
        VelvetServer::with_mailer(cfg, Arc::new(MemoryMailer::default()), clock).unwrap()
    };
    TestServer::start_built(dir, tweak, build).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_begin_from_a_session_another_commit_revoked_is_signed_out() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token_a, old) = signup(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(old).await.unwrap().unwrap();
    let (b, token_b) = untouched_session(&s, &account).await;

    // B's begin is past the session check when A's rotation commits.
    let stale = SlowWrite::account_call(&s, &b, &token_b, "rotate/begin").await;
    let pending = begin(&s, &token_a).await;
    let v = version_id(&add_version(&s.s(&token_a), pending, Uuid::nil()).await);
    assert_eq!(rotate(&s, "commit", &token_a).await.status, 200);

    assert_eq!(stale.finish().await, (401, "signed_out".into()));
    assert_eq!(s.db.rotation(account.id).await.unwrap(), None);
    // The rotated account takes writes.
    assert_eq!(sync(&s, &token_a, pending, v).await.0, 200);
}

/// The caller check already refuses a disabled account before `current()`;
/// `current()`'s own check is defence in depth for one disabled in between.
#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_account_cannot_rotate() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(old).await.unwrap().unwrap();
    s.db.set_disabled(account.id, true).await.unwrap();
    for step in ["begin", "commit", "abort"] {
        let a = rotate(&s, step, &token).await;
        assert_eq!((a.status, a.error()), (403, "account_disabled"), "{step}");
    }
    assert_eq!(s.db.rotation(account.id).await.unwrap(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_from_a_session_revoked_meanwhile_is_signed_out() {
    let dir = TempDir::new().unwrap();
    let clock = Arc::new(ManualClock::default());
    let s = start_with_clock(dir.path(), clock.clone()).await;
    let (token_b, old) = signup(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(old).await.unwrap().unwrap();
    let (a, token_a) = untouched_session(&s, &account).await;
    let pending = begin(&s, &token_a).await;
    assert_eq!(sync(&s, &token_a, pending, Uuid::nil()).await.0, 200);

    // A's commit is past the session check when B revokes A.
    clock.advance(Duration::from_secs(120));
    let commit = SlowWrite::account_call(&s, &a, &token_a, "rotate/commit").await;
    let resp = reqwest::Client::new()
        .delete(format!("{}/account/api/sessions/{}", s.base, a.id))
        .bearer_auth(&token_b)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 204);

    assert_eq!(commit.finish().await, (401, "signed_out".into()));
    // Nothing moved, and B is still signed in.
    let me = get(&s, "me", &token_b).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.uuid("client_id"), old);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rotation_whose_session_is_gone_does_not_block_writes() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token_a, old) = signup(&s, "ana@example.com").await;
    let token_b = login(&s, "ana@example.com").await;
    let v1 = version_id(&add_version(&s.s(&token_a), old, Uuid::nil()).await);
    let pending = begin(&s, &token_a).await;
    assert_eq!(
        sync(&s, &token_b, old, v1).await,
        (423, "rotation_in_progress".into())
    );

    // The rotating device signs out: the old id takes writes again.
    assert_eq!(
        post(&s, "logout", Some(&token_a), json!({})).await.status,
        204
    );
    version_id(&add_version(&s.s(&token_b), old, v1).await);
    // Nobody can use the pending id or commit; abort still clears it.
    assert_eq!(
        sync(&s, &token_b, pending, Uuid::nil()).await,
        (403, "wrong_client".into())
    );
    let commit = rotate(&s, "commit", &token_b).await;
    assert_eq!((commit.status, commit.error()), (409, "no_rotation"));
    assert_eq!(rotate(&s, "abort", &token_b).await.status, 204);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_ends_the_write_block_of_a_rotation_it_signed_out() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token, old) = signup(&s, "ana@example.com").await;
    let account = s.db.account_by_client_id(old).await.unwrap().unwrap();
    let v1 = version_id(&add_version(&s.s(&token), old, Uuid::nil()).await);
    begin(&s, &token).await;

    let now = common::now_ms();
    let (_, link) =
        s.db.create_email_token(account.id, EmailPurpose::Reset, now + 3_600_000, now)
            .await
            .unwrap();
    let reset = post(
        &s,
        "reset/confirm",
        None,
        json!({ "token": link, "new_password": PASSWORD }),
    )
    .await;
    assert_eq!(reset.status, 204, "{}", reset.body);

    let fresh = login(&s, "ana@example.com").await;
    let v2 = version_id(&add_version(&s.s(&fresh), old, v1).await);
    assert_eq!(sync(&s, &fresh, old, v2).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_to_the_pending_id_push_nobody() {
    let dir = TempDir::new().unwrap();
    let s = start_in(dir.path()).await;
    let (token_a, old) = signup(&s, "ana@example.com").await;
    let token_b = login(&s, "ana@example.com").await;
    let push = Endpoint::start().await;
    assert_eq!(s.register(&token_b, &push.url("b")).await, 204);

    assert_eq!(sync(&s, &token_a, old, Uuid::nil()).await.0, 200);
    push.wait_for("b", 1).await;
    tokio::time::sleep(Duration::from_millis(600)).await;

    let pending = begin(&s, &token_a).await;
    assert_eq!(sync(&s, &token_a, pending, Uuid::nil()).await.0, 200);
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(push.count("b"), 1);
}

// ---- the sweeper ----

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_between_a_commit_and_its_purge_is_finished_by_the_sweeper() {
    let dir = TempDir::new().unwrap();
    let old = Uuid::new_v4();
    let pending = Uuid::new_v4();
    {
        let s = start_in(dir.path()).await;
        let account = s.account(old).await;
        let (session, token) = s.session(&account).await;
        assert_eq!(sync(&s, &token, old, Uuid::nil()).await.0, 200);
        s.db.begin_rotation(account.id, pending, session.id, now_ms())
            .await
            .unwrap();
        assert_eq!(sync(&s, &token, pending, Uuid::nil()).await.0, 200);
        // Before the commit, a sweep leaves both ids alone.
        s.service.sweep().await;
        assert!(has_versions(dir.path(), old).await);
        assert!(has_versions(dir.path(), pending).await);
        // `rotate/commit`'s database step; the server stops before the purge.
        let moved = s.db.commit_rotation(account.id, session.id, now_ms()).await;
        assert_eq!(moved.unwrap(), Some((old, pending)));
    }

    let s = start_in(dir.path()).await;
    s.service.sweep().await;
    assert!(!has_versions(dir.path(), old).await);
    assert!(has_versions(dir.path(), pending).await);
    assert!(s.db.pending_purges().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweeper_purges_a_pending_rotation_of_an_account_it_removes() {
    let dir = TempDir::new().unwrap();
    // SMTP on, confirmation off: the account can rotate unconfirmed.
    let server = |confirm: bool, clock: Arc<ManualClock>| {
        let mailer = Arc::new(MemoryMailer::default());
        let tweak = move |cfg: &mut Config| {
            cfg.signup = SignupMode::Open;
            cfg.smtp_url = Some("smtp://localhost:2525".into());
            cfg.smtp_from = Some("Velvet <velvet@example.com>".into());
            cfg.limits.require_email_confirmation = confirm;
        };
        let build = move |cfg| VelvetServer::with_mailer(cfg, mailer, clock).unwrap();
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
