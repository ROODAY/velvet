//! Shared helpers: an in-process velvet-server, a fake UnifiedPush endpoint, a
//! raw protocol client and a stock `taskchampion-sync-server`.
#![allow(dead_code)] // each test binary uses a different subset

use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use tempfile::TempDir;
use uuid::Uuid;
use velvet_server::accounts::db::{Account, Db, Session, SessionKind};
use velvet_server::accounts::scopes::Scopes;
use velvet_server::testing::Receiver;
use velvet_server::{Config, DB_FILE, VelvetServer};

pub const SEGMENT: &str = "application/vnd.taskchampion.history-segment";
pub const SNAPSHOT: &str = "application/vnd.taskchampion.snapshot";

/// A valid subscription key pair (the RFC 8291 example's) whose private half
/// nobody holds: registrations that never need reading.
pub const TEST_P256DH: &str =
    "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
pub const TEST_AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

/// The test servers' `WEB_URL`.
pub const WEB_URL: &str = "http://web.test";

/// An in-process velvet-server on a random local port, with `WEB_URL` set to
/// [`WEB_URL`].
pub struct TestServer {
    /// `http://127.0.0.1:<port><prefix>`: the URL devices sync through.
    pub base: String,
    pub service: VelvetServer,
    /// A second connection to the server's accounts database.
    pub db: Db,
    _dir: Option<TempDir>,
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

static NEXT_EMAIL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl TestServer {
    pub async fn start(tweak: impl FnOnce(&mut Config)) -> TestServer {
        let dir = TempDir::new().unwrap();
        let mut server = TestServer::start_in(dir.path(), tweak).await;
        server._dir = Some(dir);
        server
    }

    /// A server on an existing `DATA_DIR` (left in place afterwards).
    pub async fn start_in(data_dir: &FsPath, tweak: impl FnOnce(&mut Config)) -> TestServer {
        TestServer::start_built(data_dir, tweak, |cfg| VelvetServer::new(cfg).unwrap()).await
    }

    /// Like [`TestServer::start`], with the server built by `build` (for
    /// `VelvetServer::with_mailer`).
    pub async fn start_with(
        tweak: impl FnOnce(&mut Config),
        build: impl FnOnce(Config) -> VelvetServer,
    ) -> TestServer {
        let dir = TempDir::new().unwrap();
        let mut server = TestServer::start_built(dir.path(), tweak, build).await;
        server._dir = Some(dir);
        server
    }

    /// [`TestServer::start_with`] on an existing `DATA_DIR` (left in place).
    pub async fn start_built(
        data_dir: &FsPath,
        tweak: impl FnOnce(&mut Config),
        build: impl FnOnce(Config) -> VelvetServer,
    ) -> TestServer {
        let mut cfg = Config::new(data_dir.to_path_buf());
        cfg.web_url = WEB_URL.to_string();
        cfg.allow_http_endpoints = true; // the fake endpoint is plain http
        cfg.coalesce = Duration::from_millis(300);
        cfg.retry_backoff = Duration::from_millis(50);
        tweak(&mut cfg);
        let prefix = cfg.prefix.clone();
        let service = build(cfg);
        let db = Db::open(&data_dir.join(DB_FILE)).unwrap();
        let addr = serve(service.router()).await;
        TestServer {
            base: format!("http://{addr}{prefix}"),
            service,
            db,
            _dir: None,
        }
    }

    /// A new account (made in the database) with `client_id`.
    pub async fn account(&self, client_id: Uuid) -> Account {
        let n = NEXT_EMAIL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.db
            .create_account(&format!("user{n}@example.com"), "x", client_id, now_ms())
            .await
            .unwrap()
    }

    /// A new account (made in the database) with a device session: the
    /// session route's base URL and the account's client id.
    pub async fn syncing(&self) -> (String, Uuid) {
        let client = Uuid::new_v4();
        let account = self.account(client).await;
        let (_, token) = self.session(&account).await;
        (self.s(&token), client)
    }

    /// Writes a first version for `client` and leaves it with no account,
    /// as a deleted account or a stock server leaves its data: through a
    /// stand-in account's session, the account deleted afterwards.
    pub async fn orphan(&self, client: Uuid) -> Uuid {
        let stand_in = self.account(client).await;
        let (_, token) = self.session(&stand_in).await;
        let resp = add_version(&self.s(&token), client, Uuid::nil()).await;
        assert_eq!(resp.status(), 200);
        assert!(self.db.delete_account(stand_in.id).await.unwrap());
        version_id(&resp)
    }

    /// A new device session for the account, with its token.
    pub async fn session(&self, account: &Account) -> (Session, String) {
        self.db
            .create_session(
                account.id,
                SessionKind::Device,
                "phone",
                Scopes::ALL,
                None,
                now_ms(),
            )
            .await
            .unwrap()
    }

    /// The session route's base URL for `token`.
    pub fn s(&self, token: &str) -> String {
        format!("{}/s/{token}", self.base)
    }

    /// Registers `endpoint` for the session with `token`, with the fixed
    /// subscription keys [`TEST_P256DH`] and [`TEST_AUTH`] (pushes to them
    /// encrypt, but can't be read).
    pub async fn register(&self, token: &str, endpoint: &str) -> u16 {
        self.register_keys(token, endpoint, Some((TEST_P256DH, TEST_AUTH)))
            .await
    }

    /// Registers `endpoint` with a receiver's keys, so its pushes can be
    /// decrypted.
    pub async fn register_for(&self, token: &str, endpoint: &str, to: &Receiver) -> u16 {
        self.register_keys(token, endpoint, Some((&to.p256dh(), &to.auth())))
            .await
    }

    /// Registers with the given `(p256dh, auth)` body fields, or none.
    pub async fn register_keys(
        &self,
        token: &str,
        endpoint: &str,
        keys: Option<(&str, &str)>,
    ) -> u16 {
        let mut body = serde_json::json!({
            "transport": "unifiedpush",
            "endpoint": endpoint,
        });
        if let Some((p256dh, auth)) = keys {
            body["p256dh"] = p256dh.into();
            body["auth"] = auth.into();
        }
        reqwest::Client::new()
            .post(format!("{}/push/register", self.base))
            .bearer_auth(token)
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&body).unwrap())
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    /// The sessions with a live registration for the account, oldest first.
    pub async fn registered(&self, account_id: i64) -> Vec<i64> {
        self.service
            .registrations(account_id)
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.session_id)
            .collect()
    }
}

/// Serves `app` on a random local port, with the peer address available
/// (as the binary serves it).
pub async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

/// One POST the fake endpoint received.
#[derive(Clone, Debug)]
pub struct Hit {
    pub name: String,
    pub headers: HeaderMap,
    pub body: Bytes,
    pub at: Instant,
}

/// Decodes base64url without padding.
pub fn b64url_decode(s: &str) -> Vec<u8> {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0u32);
    for c in s.bytes() {
        acc = acc << 6 | A.iter().position(|&x| x == c).expect("base64url") as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

impl Hit {
    /// The header's value, or an empty string.
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }

    /// The push's plaintext, for a hit sent to `receiver`'s keys.
    pub fn decrypt(&self, receiver: Receiver) -> Vec<u8> {
        receiver
            .decrypt(&self.body)
            .expect("a push for the receiver")
    }
}

/// A fake UnifiedPush endpoint. The endpoint `<base>/<name>` answers by the
/// name's first word: `gone-*` 410, `missing-*` 404, `fail-*` 500, else 200.
#[derive(Clone)]
pub struct Endpoint {
    pub base: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Endpoint {
    pub async fn start() -> Endpoint {
        let hits: Arc<Mutex<Vec<Hit>>> = Arc::default();
        let app = Router::new()
            .route("/{name}", post(record))
            .with_state(hits.clone());
        let addr = serve(app).await;
        Endpoint {
            base: format!("http://{addr}"),
            hits,
        }
    }

    pub fn url(&self, name: &str) -> String {
        format!("{}/{name}", self.base)
    }

    pub fn hits(&self, name: &str) -> Vec<Hit> {
        let hits = self.hits.lock().unwrap();
        hits.iter().filter(|h| h.name == name).cloned().collect()
    }

    pub fn count(&self, name: &str) -> usize {
        self.hits(name).len()
    }

    /// Waits until `name` has at least `n` hits; panics after 10 s.
    pub async fn wait_for(&self, name: &str, n: usize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.count(name) < n {
            assert!(
                Instant::now() < deadline,
                "{name}: {} hits, wanted {n}",
                self.count(name)
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

async fn record(
    State(hits): State<Arc<Mutex<Vec<Hit>>>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    hits.lock().unwrap().push(Hit {
        name: name.clone(),
        headers,
        body,
        at: Instant::now(),
    });
    match name.split('-').next() {
        Some("gone") => StatusCode::GONE,
        Some("missing") => StatusCode::NOT_FOUND,
        Some("fail") => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::OK,
    }
}

/// A raw protocol request: `POST <url>/v1/client/<what>` with a body.
pub async fn post_raw(
    url: &str,
    what: &str,
    client: Uuid,
    content_type: &str,
    body: impl Into<reqwest::Body>,
) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{url}/v1/client/{what}"))
        .header("X-Client-Id", client.to_string())
        .header("Content-Type", content_type)
        .body(body)
        .send()
        .await
        .unwrap()
}

/// `add-version/<parent>` with an opaque body (the server doesn't decrypt).
pub async fn add_version(url: &str, client: Uuid, parent: Uuid) -> reqwest::Response {
    post_raw(
        url,
        &format!("add-version/{parent}"),
        client,
        SEGMENT,
        b"opaque segment".as_slice(),
    )
    .await
}

/// The new version id from a `200` add-version.
pub fn version_id(resp: &reqwest::Response) -> Uuid {
    let v = resp.headers()["x-version-id"].to_str().unwrap();
    Uuid::parse_str(v).unwrap()
}

/// A stock `taskchampion-sync-server` on a random local port. Killed on
/// drop; its data directory is the caller's.
pub struct StockServer {
    pub url: String,
    child: Child,
}

impl Drop for StockServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The installed `taskchampion-sync-server`: `$TASKCHAMPION_SYNC_SERVER`, the
/// one on `PATH`, or the one `cargo install` put in `$CARGO_HOME/bin` (CI
/// installs it there).
fn sync_server_binary() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("TASKCHAMPION_SYNC_SERVER") {
        return Some(PathBuf::from(p));
    }
    let name = format!("taskchampion-sync-server{}", std::env::consts::EXE_SUFFIX);
    let on_path = std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(&name))
            .find(|bin| bin.is_file())
    });
    if on_path.is_some() {
        return on_path;
    }
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".cargo"))
        })?;
    let bin = cargo_home.join("bin").join(name);
    bin.exists().then_some(bin)
}

impl StockServer {
    /// Starts the stock server on `data_dir`. `None` (after an `eprintln!`)
    /// when the binary isn't installed locally. Panics if `CI` is set and
    /// it's missing.
    pub async fn start(data_dir: &FsPath) -> Option<StockServer> {
        let Some(bin) = sync_server_binary() else {
            if std::env::var_os("CI").is_some() {
                panic!("taskchampion-sync-server must be installed when CI is set");
            }
            eprintln!("taskchampion-sync-server not found; skipping");
            return None;
        };
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let child = Command::new(bin)
            .args(["--listen", &format!("127.0.0.1:{port}")])
            .arg("--data-dir")
            .arg(data_dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let server = StockServer {
            url: format!("http://127.0.0.1:{port}"),
            child,
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if reqwest::get(&server.url).await.is_ok() {
                return Some(server);
            }
            assert!(Instant::now() < deadline, "sync server didn't start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

/// An open event stream, read as it arrives.
pub struct Stream {
    resp: reqwest::Response,
    pub text: String,
    ended: bool,
    /// When each `sync` was first seen.
    pub sync_times: Vec<Instant>,
}

pub async fn connect(server: &TestServer, token: &str) -> reqwest::Response {
    reqwest::Client::new()
        .get(format!("{}/push/events", server.base))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
}

pub async fn open(server: &TestServer, token: &str) -> Stream {
    let resp = connect(server, token).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    assert_eq!(resp.headers()["cache-control"], "no-store");
    assert_eq!(resp.headers()["x-accel-buffering"], "no");
    let mut s = Stream {
        resp,
        text: String::new(),
        ended: false,
        sync_times: Vec::new(),
    };
    // The comment that gets the headers flushed.
    s.read_for(Duration::from_millis(200)).await;
    assert!(s.text.starts_with(": k\n\n"), "{:?}", s.text);
    s.text.clear();
    s
}

impl Stream {
    /// Reads for `dur` (or until the stream ends), appending to `text`.
    pub async fn read_for(&mut self, dur: Duration) {
        let deadline = tokio::time::Instant::now() + dur;
        while !self.ended {
            match tokio::time::timeout_at(deadline, self.resp.chunk()).await {
                Err(_) => return,
                Ok(Ok(Some(chunk))) => {
                    self.text.push_str(&String::from_utf8_lossy(&chunk));
                    while self.sync_times.len() < self.syncs() {
                        self.sync_times.push(Instant::now());
                    }
                }
                Ok(_) => self.ended = true,
            }
        }
    }

    /// The `sync` events seen so far.
    pub fn syncs(&self) -> usize {
        self.text.matches("event: sync\ndata:\n\n").count()
    }

    /// Waits up to `dur` for the stream to end.
    pub async fn ends_within(&mut self, dur: Duration) -> bool {
        self.read_for(dur).await;
        self.ended
    }
}
