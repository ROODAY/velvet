//! The gate: every sync request passes a session check, or the account's
//! Taskwarrior switch on the plain route. Accounts are made directly in the
//! database; the account API comes later.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::{SNAPSHOT, TestServer, add_version, post_raw, version_id};
use prio_core::ListKey;
use prio_core::NewTask;
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::test_support::{LegacyAccount as Key, today};
use prio_core::views::list_view;
use prio_server::accounts::db::{Account, Db, Session, SessionKind};
use prio_server::accounts::scopes::Scopes;
use prio_server::{Config, DB_FILE};
use tempfile::TempDir;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use uuid::Uuid;

const NO_STORE: Option<&str> = Some("no-store, max-age=0");

/// A server on its own data directory, and a second connection to its
/// accounts database.
struct Fixture {
    server: TestServer,
    db: Db,
    _dir: TempDir,
}

async fn fixture(tweak: impl FnOnce(&mut Config)) -> Fixture {
    let dir = TempDir::new().unwrap();
    let server = TestServer::start_in(dir.path(), tweak).await;
    let db = Db::open(&dir.path().join(DB_FILE)).unwrap();
    Fixture {
        server,
        db,
        _dir: dir,
    }
}

/// `ALLOW_ANY_CLIENT` off, as in production.
async fn strict() -> Fixture {
    fixture(|c| c.allow_any_client = false).await
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Fixture {
    /// A new account with `client_id`.
    async fn account(&self, client_id: Uuid) -> Account {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.db
            .create_account(&format!("user{n}@example.com"), "x", client_id, 2, now_ms())
            .await
            .unwrap()
    }

    /// A device session for the account, last used at `last_used_ms`.
    async fn session_at(&self, account: &Account, last_used_ms: i64) -> (Session, String) {
        self.db
            .create_session(
                account.id,
                SessionKind::Device,
                "phone",
                Scopes::ALL,
                None,
                last_used_ms,
            )
            .await
            .unwrap()
    }

    async fn session(&self, account: &Account) -> (Session, String) {
        self.session_at(account, now_ms()).await
    }

    /// The session route's base URL for `token`.
    fn s(&self, token: &str) -> String {
        format!("{}/s/{token}", self.server.base)
    }
}

async fn error_of(resp: reqwest::Response) -> (u16, String) {
    let status = resp.status().as_u16();
    assert_eq!(
        resp.headers()
            .get("cache-control")
            .map(|v| v.to_str().unwrap()),
        NO_STORE,
        "status {status}"
    );
    let body: serde_json::Value = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap();
    (status, body["error"].as_str().unwrap().to_string())
}

fn get(url: String, client: Uuid) -> reqwest::RequestBuilder {
    reqwest::Client::new()
        .get(url)
        .header("X-Client-Id", client.to_string())
}

async fn child_of(base: &str, client: Uuid, parent: Uuid) -> reqwest::Response {
    get(
        format!("{base}/v1/client/get-child-version/{parent}"),
        client,
    )
    .send()
    .await
    .unwrap()
}

async fn snapshot(base: &str, client: Uuid) -> reqwest::Response {
    get(format!("{base}/v1/client/snapshot"), client)
        .send()
        .await
        .unwrap()
}

async fn add_snapshot(base: &str, client: Uuid, version: Uuid) -> reqwest::Response {
    post_raw(
        base,
        &format!("add-snapshot/{version}"),
        client,
        SNAPSHOT,
        b"opaque snapshot".as_slice(),
    )
    .await
}

/// One request to each of the four endpoints.
async fn all_four(base: &str, client: Uuid) -> Vec<reqwest::Response> {
    let v = Uuid::new_v4();
    vec![
        add_version(base, client, Uuid::nil()).await,
        child_of(base, client, Uuid::nil()).await,
        add_snapshot(base, client, v).await,
        snapshot(base, client).await,
    ]
}

async fn assert_all_refused(base: &str, client: Uuid, status: u16, code: &str) {
    for resp in all_four(base, client).await {
        let url = resp.url().path().to_string();
        assert_eq!(error_of(resp).await, (status, code.to_string()), "{url}");
    }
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

/// The key, synced through `url`.
fn via(key: &Key, url: &str) -> prio_core::sync::SyncConfig {
    Key {
        url: url.to_string(),
        ..key.clone()
    }
    .config(false)
}

#[tokio::test(flavor = "multi_thread")]
async fn session_route_syncs_for_its_account() {
    let f = fixture(|c| {
        c.allow_any_client = false;
        c.prefix = "/sync".into();
    })
    .await;
    let key = Key::new(&f.server.base);
    let account = f.account(key.client_id).await;
    // Each device has its own session; one was last used long ago.
    let (old, token_a) = f.session_at(&account, 0).await;
    let (_, token_b) = f.session(&account).await;
    let (a, b) = (engine().await, engine().await);

    a.exec(Command::AddTask(new_task("from a"))).await.unwrap();
    a.sync(via(&key, &f.s(&token_a))).await.unwrap();
    b.sync(via(&key, &f.s(&token_b))).await.unwrap();
    assert_eq!(titles(&b), ["from a"]);

    b.exec(Command::AddTask(new_task("from b"))).await.unwrap();
    b.sync(via(&key, &f.s(&token_b))).await.unwrap();
    a.sync(via(&key, &f.s(&token_a))).await.unwrap();
    assert_eq!(titles(&a), ["from a", "from b"]);

    // A successful request records the session's use.
    let sessions = f.db.sessions(account.id).await.unwrap();
    let used = sessions.iter().find(|s| s.id == old.id).unwrap();
    assert!(used.last_used_ms > 0, "{used:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_or_revoked_token_is_401_signed_out() {
    let f = strict().await;
    let client = Uuid::new_v4();
    let account = f.account(client).await;
    let (session, token) = f.session(&account).await;
    assert_eq!(
        add_version(&f.s(&token), client, Uuid::nil())
            .await
            .status(),
        200
    );

    assert_all_refused(&f.s("no-such-token"), client, 401, "signed_out").await;

    assert!(f.db.revoke_session(session.id).await.unwrap());
    assert_all_refused(&f.s(&token), client, 401, "signed_out").await;

    // An expired token.
    let (_, expired) =
        f.db.create_session(
            account.id,
            SessionKind::Token,
            "agent",
            Scopes::SYNC,
            Some(now_ms() - 1),
            now_ms() - 10,
        )
        .await
        .unwrap();
    assert_all_refused(&f.s(&expired), client, 401, "signed_out").await;

    // Upstream's 400 for a missing or bad client id still comes first.
    let resp = reqwest::Client::new()
        .get(format!("{}/v1/client/snapshot", f.s(&token)))
        .header("X-Client-Id", "not-a-uuid")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    assert_eq!(
        resp.headers()
            .get("cache-control")
            .map(|v| v.to_str().unwrap()),
        NO_STORE
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn session_cannot_reach_another_accounts_client() {
    // Even with the test flag on.
    let f = fixture(|_| {}).await;
    let (one, two) = (Uuid::new_v4(), Uuid::new_v4());
    let first = f.account(one).await;
    let second = f.account(two).await;
    let (_, token_one) = f.session(&first).await;
    let (_, token_two) = f.session(&second).await;
    let v = version_id(&add_version(&f.s(&token_two), two, Uuid::nil()).await);

    assert_all_refused(&f.s(&token_one), two, 403, "wrong_client").await;
    // A random id is no better.
    assert_all_refused(&f.s(&token_one), Uuid::new_v4(), 403, "wrong_client").await;

    // Account two's data is as it was.
    let own = f.s(&token_two);
    assert_eq!(child_of(&own, two, Uuid::nil()).await.status(), 200);
    assert_eq!(child_of(&own, two, v).await.status(), 404);
    assert_eq!(snapshot(&own, two).await.status(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_route_needs_the_taskwarrior_switch() {
    let f = strict().await;
    let base = f.server.base.clone();
    let key = Key::new(&base);
    let account = f.account(key.client_id).await;
    let e = engine().await;
    e.exec(Command::AddTask(new_task("from taskwarrior")))
        .await
        .unwrap();

    // Off: refused, and a real sync fails.
    assert_all_refused(&base, key.client_id, 401, "sign_in_required").await;
    assert!(e.sync(via(&key, &base)).await.is_err());
    // An id no account owns, without the test flag: refused.
    assert_all_refused(&base, Uuid::new_v4(), 401, "sign_in_required").await;

    // On: a real sync works, and a session sees the same data.
    assert!(f.db.set_allow_taskwarrior(account.id, true).await.unwrap());
    e.sync(via(&key, &base)).await.unwrap();
    let (_, token) = f.session(&account).await;
    let phone = engine().await;
    phone.sync(via(&key, &f.s(&token))).await.unwrap();
    assert_eq!(titles(&phone), ["from taskwarrior"]);

    // Off again: refused again.
    assert!(f.db.set_allow_taskwarrior(account.id, false).await.unwrap());
    assert_all_refused(&base, key.client_id, 401, "sign_in_required").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_any_client_opens_the_plain_route_only() {
    let f = fixture(|c| c.allow_any_client = true).await;
    let base = f.server.base.clone();
    let client = Uuid::new_v4();
    assert_eq!(add_version(&base, client, Uuid::nil()).await.status(), 200);
    assert_eq!(snapshot(&base, client).await.status(), 404);

    assert_all_refused(&f.s("no-such-token"), client, 401, "signed_out").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_any_client_never_opens_an_accounts_client() {
    // R13: the flag is for ids no account owns; it never bypasses an
    // account's Taskwarrior switch.
    let f = fixture(|c| c.allow_any_client = true).await;
    let client = Uuid::new_v4();
    let account = f.account(client).await;
    assert_all_refused(&f.server.base, client, 401, "sign_in_required").await;

    // Nor a pending rotation's id.
    let (session, token) = f.session(&account).await;
    let pending = Uuid::new_v4();
    f.db.begin_rotation(account.id, pending, session.id, now_ms())
        .await
        .unwrap();
    assert_all_refused(&f.server.base, pending, 401, "sign_in_required").await;
    assert_eq!(
        add_version(&f.s(&token), pending, Uuid::nil())
            .await
            .status(),
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn disabled_account_is_403() {
    let f = fixture(|_| {}).await;
    let client = Uuid::new_v4();
    let account = f.account(client).await;
    let (_, token) = f.session(&account).await;
    f.db.set_allow_taskwarrior(account.id, true).await.unwrap();
    assert!(f.db.set_disabled(account.id, true).await.unwrap());

    assert_all_refused(&f.s(&token), client, 403, "account_disabled").await;
    assert_all_refused(&f.server.base, client, 403, "account_disabled").await;

    f.db.set_disabled(account.id, false).await.unwrap();
    assert_eq!(
        add_version(&f.s(&token), client, Uuid::nil())
            .await
            .status(),
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pending_rotation_blocks_writes_to_the_old_id() {
    let f = strict().await;
    let old = Uuid::new_v4();
    let account = f.account(old).await;
    let (rotating, token) = f.session(&account).await;
    let (_, other_token) = f.session(&account).await;
    let s = f.s(&token);
    let v = version_id(&add_version(&s, old, Uuid::nil()).await);

    let pending = Uuid::new_v4();
    f.db.begin_rotation(account.id, pending, rotating.id, now_ms())
        .await
        .unwrap();

    // Writes to the old id are blocked, from every session and the plain route.
    f.db.set_allow_taskwarrior(account.id, true).await.unwrap();
    for base in [s.clone(), f.s(&other_token), f.server.base.clone()] {
        let added = add_version(&base, old, v).await;
        assert_eq!(error_of(added).await, (423, "rotation_in_progress".into()));
        let snap = add_snapshot(&base, old, v).await;
        assert_eq!(error_of(snap).await, (423, "rotation_in_progress".into()));
        // Reads pass.
        assert_eq!(child_of(&base, old, Uuid::nil()).await.status(), 200);
        assert_eq!(child_of(&base, old, v).await.status(), 404);
        assert_eq!(snapshot(&base, old).await.status(), 404);
    }

    // The pending id: the rotating session only.
    let p = version_id(&add_version(&s, pending, Uuid::nil()).await);
    assert_eq!(add_snapshot(&s, pending, p).await.status(), 200);
    assert_eq!(snapshot(&s, pending).await.status(), 200);
    assert_all_refused(&f.s(&other_token), pending, 403, "wrong_client").await;
    assert_all_refused(&f.server.base, pending, 401, "sign_in_required").await;

    // A rotation begun by another account's session is not this one's.
    let stranger = f.account(Uuid::new_v4()).await;
    let (stranger_session, stranger_token) = f.session(&stranger).await;
    let other_pending = Uuid::new_v4();
    f.db.begin_rotation(account.id, other_pending, stranger_session.id, now_ms())
        .await
        .unwrap();
    assert_all_refused(&f.s(&stranger_token), other_pending, 403, "wrong_client").await;
    assert_all_refused(&s, other_pending, 403, "wrong_client").await;

    // Once the rotation is gone, the old id takes writes again.
    f.db.delete_rotation(account.id).await.unwrap();
    assert_eq!(add_version(&s, old, v).await.status(), 200);
}

// ---- logs ----

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The only test here that installs a subscriber; the other tests' requests
/// land in the capture too, which is fine.
#[tokio::test(flavor = "multi_thread")]
async fn logs_never_contain_the_token() {
    let captured = Captured::default();
    let writer = captured.clone();
    tracing_subscriber::registry()
        .with(prio_server::log_filter(tracing::Level::TRACE))
        .with(tracing_subscriber::fmt::layer().with_writer(move || writer.clone()))
        .init();

    let f = fixture(|c| {
        c.allow_any_client = false;
        c.prefix = "/sync".into();
    })
    .await;
    let key = Key::new(&f.server.base);
    let account = f.account(key.client_id).await;
    let (_, token) = f.session(&account).await;
    let e = engine().await;
    e.exec(Command::AddTask(new_task("logged"))).await.unwrap();
    e.sync(via(&key, &f.s(&token))).await.unwrap();
    // A refusal is logged too.
    let refused = add_version(&f.s(&token), Uuid::new_v4(), Uuid::nil()).await;
    assert_eq!(refused.status(), 403);

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(!logs.contains(&token), "token in logs:\n{logs}");
    assert!(
        logs.contains("/sync/s/<token>/v1/client/add-version/"),
        "no redacted path in:\n{logs}"
    );
    assert!(logs.contains("403"), "no status in:\n{logs}");
    assert!(logs.contains("POST"), "no method in:\n{logs}");
}
