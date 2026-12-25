//! Helpers shared by tests.

/// A store over fresh in-memory storage, for tests.
pub async fn mem_store(
    tz: chrono_tz::Tz,
) -> crate::store::Store<taskchampion::storage::inmemory::InMemoryStorage> {
    crate::store::Store::open(taskchampion::storage::inmemory::InMemoryStorage::new(), tz)
        .await
        .expect("open in-memory store")
}

/// Writes `records` straight into the SQLite store in `dir`, as an engine on
/// another version of Velvet would have left them (no settings record is
/// added). For tests of how the CLI meets data it did not write.
#[cfg(feature = "native")]
pub async fn seed_sqlite(
    dir: &std::path::Path,
    records: Vec<(uuid::Uuid, std::collections::HashMap<String, String>)>,
) {
    std::fs::create_dir_all(dir).expect("create the data dir");
    let storage = taskchampion::SqliteStorage::new(
        dir.to_path_buf(),
        taskchampion::storage::AccessMode::ReadWrite,
        true,
    )
    .await
    .expect("open sqlite");
    let mut store = crate::store::Store::open_bare(storage, chrono_tz::UTC)
        .await
        .expect("open store");
    store.import_as_new(records).await.expect("seed records");
}

/// A "today" far in the future, so no repeat successor is hidden.
pub fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2100, 1, 1).expect("valid date")
}

/// A "now" on that day, far in the future, so no wait is still ahead.
pub fn now() -> chrono::DateTime<chrono::Utc> {
    today().and_hms_opt(0, 0, 0).expect("valid time").and_utc()
}

/// A bare client id and secret plus the URL they are used with, without an
/// account or a session: for syncs that never reach a velvet-server. Tests of
/// Velvet's sync use `Account` on a [`VelvetServer`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlainClient {
    pub url: String,
    pub client_id: uuid::Uuid,
    pub secret: [u8; 32],
}

impl PlainClient {
    /// A new client id and a random secret, for the server at `url`.
    pub fn new(url: &str) -> PlainClient {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("operating system randomness is available");
        PlainClient {
            url: url.to_string(),
            client_id: uuid::Uuid::new_v4(),
            secret,
        }
    }

    pub fn config(&self, avoid_snapshots: bool) -> crate::sync::SyncConfig {
        crate::sync::SyncConfig {
            url: self.url.clone(),
            client_id: self.client_id,
            secret: self.secret.to_vec(),
            avoid_snapshots,
        }
    }
}

/// A velvet-server process of its own ([`spawn_velvet_server`]), on a free local
/// port with an empty temporary `DATA_DIR`. Dropping it stops the server and
/// removes the directory.
pub struct VelvetServer {
    /// `http://127.0.0.1:<port>/sync`: the base devices sync through and the
    /// account API is under.
    pub url: String,
    bin: std::path::PathBuf,
    env: Vec<(&'static str, String)>,
    child: std::process::Child,
    dir: std::path::PathBuf,
}

impl VelvetServer {
    /// Runs `f` on the sync data's files while the server is stopped, then
    /// starts it again, at the same address.
    fn while_stopped<T>(&mut self, f: impl FnOnce(&[std::path::PathBuf]) -> T) -> T {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let files: Vec<_> = ["", "-wal", "-shm"]
            .iter()
            .map(|s| {
                self.dir
                    .join(format!("taskchampion-sync-server.sqlite3{s}"))
            })
            .collect();
        let out = f(&files);
        let log = std::fs::File::create(self.dir.join("again.log")).expect("create the log");
        self.child = std::process::Command::new(&self.bin)
            .envs(self.env.iter().map(|(k, v)| (*k, v)))
            .env_remove("SMTP_URL")
            .env_remove("SMTP_FROM")
            .stdout(log.try_clone().expect("the log"))
            .stderr(log)
            .spawn()
            .expect("start the server again");
        let port = self.env[0]
            .1
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok());
        let port = port.expect("LISTEN has a port");
        for _ in 0..400 {
            if get(port, "/healthz").is_some_and(|a| a.starts_with("HTTP/1.1 200")) {
                return out;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the server didn't start again");
    }

    /// The sync data of every account, as a backup has it.
    pub fn backup(&mut self) -> Vec<Option<Vec<u8>>> {
        self.while_stopped(|files| files.iter().map(|f| std::fs::read(f).ok()).collect())
    }

    /// Puts a [`VelvetServer::backup`] back; an empty one leaves no account
    /// with anything. The accounts themselves stay.
    pub fn restore(&mut self, backup: &[Option<Vec<u8>>]) {
        self.while_stopped(|files| {
            for (n, f) in files.iter().enumerate() {
                let _ = std::fs::remove_file(f);
                if let Some(Some(bytes)) = backup.get(n) {
                    std::fs::write(f, bytes).expect("restore the sync data");
                }
            }
        })
    }

    /// Runs `velvet-server admin <args>` on this server's `DATA_DIR`, with the
    /// server's environment, and returns what it printed. Panics if it fails.
    pub fn admin(&self, args: &[&str]) -> String {
        let out = std::process::Command::new(&self.bin)
            .arg("admin")
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (*k, v)))
            .env_remove("SMTP_URL")
            .env_remove("SMTP_FROM")
            .output()
            .expect("run velvet-server admin");
        assert!(
            out.status.success(),
            "velvet-server admin {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for VelvetServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // On Windows the files can stay locked for a moment after the exit.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

/// `VELVET_SERVER_BIN`, else `<workspace>/target/debug/velvet-server[.exe]`.
fn velvet_server_bin() -> std::path::PathBuf {
    if let Some(bin) = std::env::var_os("VELVET_SERVER_BIN").filter(|b| !b.is_empty()) {
        return bin.into();
    }
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("debug")
        .join(format!("velvet-server{}", std::env::consts::EXE_SUFFIX))
}

/// The raw answer to `GET <path>` on `port`, or `None` without one.
fn get(port: u16, path: &str) -> Option<String> {
    use std::io::{Read, Write};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s =
        std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(1)).ok()?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
    let mut answer = String::new();
    s.write_all(req.as_bytes()).ok()?;
    s.read_to_string(&mut answer).ok()?;
    Some(answer)
}

/// Whether an environment variable counts as set: an empty one doesn't.
fn is_set(v: Option<std::ffi::OsString>) -> bool {
    v.is_some_and(|v| !v.is_empty())
}

/// Removes a directory when dropped, unless it was handed on with
/// [`DirGuard::keep`]: so a panic while starting a server leaves nothing.
struct DirGuard(Option<std::path::PathBuf>);

impl DirGuard {
    fn keep(mut self) -> std::path::PathBuf {
        self.0.take().expect("the guard still holds its dir")
    }
}

impl Drop for DirGuard {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Starts a fresh velvet-server ([`velvet_server_bin`]) with `PREFIX=/sync`,
/// open signup, no email and rate limits out of the way; returns once
/// `/healthz` answers. Returns `None` (after an `eprintln!`) when the binary is
/// missing locally, so the test can skip. Panics if `CI` is set and it is
/// missing.
///
/// The port is picked by binding and dropping a listener, so a test running
/// in parallel can take it first. A server that exits early, or a port
/// answered by another process, is retried on a new port (three tries).
pub fn spawn_velvet_server() -> Option<VelvetServer> {
    spawn_seeded(None)
}

/// The account database's file name in a velvet-server's `DATA_DIR`
/// (`velvet_server::DB_FILE`). The sync data is in another file.
const ACCOUNT_DB: &str = "velvet-server.sqlite3";

/// [`spawn_velvet_server`], with `DATA_DIR` holding a copy of `from`'s
/// account database and no sync data: a server the accounts moved to,
/// before any upload. `from`'s accounts are there with the same client ids,
/// sessions and tokens ([`Account::moved_to`]). Make the accounts before
/// this call: later changes on `from` aren't copied.
pub fn spawn_velvet_server_with_accounts_of(from: &VelvetServer) -> Option<VelvetServer> {
    spawn_seeded(Some(&from.dir))
}

/// [`spawn_velvet_server`], with the account database copied from `seed` (a
/// `DATA_DIR`) when given.
fn spawn_seeded(seed: Option<&std::path::Path>) -> Option<VelvetServer> {
    let bin = velvet_server_bin();
    if !bin.is_file() {
        if is_set(std::env::var_os("CI")) {
            panic!(
                "{} must exist when CI is set (cargo build -p velvet-server)",
                bin.display()
            );
        }
        eprintln!(
            "{} not found (cargo build -p velvet-server); skipping velvet-server test",
            bin.display()
        );
        return None;
    }
    let mut why = Vec::new();
    for _ in 0..3 {
        match try_spawn_velvet_server(&bin, seed) {
            Ok(server) => return Some(server),
            Err(e) => why.push(e),
        }
    }
    panic!(
        "velvet-server did not start in 3 tries:\n{}",
        why.join("\n")
    );
}

/// One try of [`spawn_velvet_server`] on a fresh port. On `Err` the child is
/// stopped and its directory removed (by dropping the [`VelvetServer`]).
fn try_spawn_velvet_server(
    bin: &std::path::Path,
    seed: Option<&std::path::Path>,
) -> Result<VelvetServer, String> {
    use std::process::{Command, Stdio};
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free local port")
        .port();
    let dir = std::env::temp_dir().join(format!("velvet-server-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create the server's data dir");
    let guard = DirGuard(Some(dir.clone()));
    if let Some(seed) = seed {
        // The database is in WAL mode: recent commits may be in `-wal` only.
        for suffix in ["", "-wal"] {
            let name = format!("{ACCOUNT_DB}{suffix}");
            let from = seed.join(&name);
            if suffix.is_empty() || from.exists() {
                std::fs::copy(&from, dir.join(&name))
                    .unwrap_or_else(|e| panic!("copy {}: {e}", from.display()));
            }
        }
    }
    let unlimited = || "100000".to_string();
    let env: Vec<(&'static str, String)> = vec![
        ("LISTEN", format!("127.0.0.1:{port}")),
        ("PREFIX", "/sync".into()),
        ("DATA_DIR", dir.to_string_lossy().into_owned()),
        ("WEB_URL", "http://web.test".into()),
        ("SIGNUP", "open".into()),
        ("RATE_SIGNUP_PER_HOUR", unlimited()),
        ("RATE_LOGIN_PER_MIN", unlimited()),
        ("RATE_LOGIN_IP_PER_MIN", unlimited()),
        ("RATE_PAIR_PER_MIN", unlimited()),
        // The "listening" line below is logged at info.
        ("LOG_LEVEL", "info".into()),
    ];
    let log_path = dir.join("server.log");
    let (out, err) = std::fs::File::create(&log_path)
        .and_then(|out| Ok((out.try_clone()?, out)))
        .unwrap_or_else(|e| panic!("create the server's log: {e}"));
    let child = Command::new(bin)
        .envs(env.iter().map(|(k, v)| (*k, v)))
        .env_remove("SMTP_URL")
        .env_remove("SMTP_FROM")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .unwrap_or_else(|e| panic!("start {}: {e}", bin.display()));
    let mut server = VelvetServer {
        url: format!("http://127.0.0.1:{port}/sync"),
        bin: bin.to_path_buf(),
        env,
        child,
        // From here on the server's Drop removes it.
        dir: guard.keep(),
    };
    let log = || std::fs::read_to_string(&log_path).unwrap_or_default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if let Ok(Some(status)) = server.child.try_wait() {
            return Err(format!("port {port}: exited ({status}):\n{}", log()));
        }
        // Only this child logs that it bound the port; then the answers are its own.
        if log().contains("velvet-server listening")
            && get(port, "/healthz").is_some_and(|a| a.starts_with("HTTP/1.1 200"))
        {
            let root = get(port, "/sync/").unwrap_or_default();
            if root.starts_with("HTTP/1.1 200") && root.contains("Velvet server v") {
                return Ok(server);
            }
            return Err(format!(
                "port {port}: GET /sync/ is not velvet-server's:\n{root}"
            ));
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("port {port}: no answer on /healthz:\n{}", log()));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The password of every [`Account`].
#[cfg(feature = "native")]
pub const TEST_PASSWORD: &str = "correct horse battery staple";

/// A throwaway account on a [`VelvetServer`], with one device session and a
/// fresh encryption key.
#[cfg(feature = "native")]
#[derive(Debug, Clone)]
pub struct Account {
    pub server: crate::sync::ServerUrl,
    pub email: String,
    pub password: String,
    pub session: crate::sync::Session,
    pub client_id: uuid::Uuid,
    pub key: crate::key::EncryptionKey,
    pub format: crate::key::KeyFormat,
}

#[cfg(feature = "native")]
impl Account {
    fn api(
        server: &crate::sync::ServerUrl,
    ) -> crate::account::AccountApi<crate::account::ReqwestHttp> {
        let http = crate::account::ReqwestHttp::new().expect("build the HTTP client");
        crate::account::AccountApi::new(server.clone(), http)
    }

    fn email() -> String {
        format!("t-{}@example.test", uuid::Uuid::new_v4())
    }

    /// Signs up a new account (`t-<uuid>@example.test`, [`TEST_PASSWORD`],
    /// key format 2) with a freshly generated key.
    pub async fn new(server: &VelvetServer) -> Account {
        let url = crate::sync::ServerUrl::parse(&server.url).expect("test server URL is valid");
        let email = Account::email();
        let signed = Account::api(&url)
            .signup(&email, TEST_PASSWORD, "test device", None)
            .await
            .expect("sign up a test account");
        Account {
            server: url,
            email,
            password: TEST_PASSWORD.to_string(),
            session: signed.session,
            client_id: signed.client_id,
            key: crate::key::EncryptionKey::generate(),
            format: signed.key_format,
        }
    }

    /// A new account on `server` with this account's key (and its own
    /// client id and session): what a server the account moves to holds
    /// before the upload.
    pub async fn on(&self, server: &VelvetServer) -> Account {
        Account {
            key: self.key.clone(),
            ..Account::new(server).await
        }
    }

    /// This account on `server`, started with
    /// [`spawn_velvet_server_with_accounts_of`] this account's server: the same
    /// account, client id, session and key, without data there yet.
    pub fn moved_to(&self, server: &VelvetServer) -> Account {
        Account {
            server: crate::sync::ServerUrl::parse(&server.url).expect("test server URL is valid"),
            ..self.clone()
        }
    }

    /// The session route's configuration for this device.
    pub fn config(&self, avoid_snapshots: bool) -> crate::sync::SyncConfig {
        crate::sync::SyncConfig::session(
            &self.server,
            &self.session,
            self.client_id,
            &self.key,
            self.format,
            avoid_snapshots,
        )
    }

    /// Another device of the same account: a new sign-in, so a new session.
    pub async fn device(&self) -> Account {
        let signed = Account::api(&self.server)
            .login(&self.email, &self.password, "test device")
            .await
            .expect("sign in another test device");
        Account {
            session: signed.session,
            ..self.clone()
        }
    }
}

/// A local HTTP server that answers every request with the raw response
/// `respond(path)` returns. Returns its base URL. The request body is read
/// and dropped; each connection serves one request.
pub fn http_server(respond: impl Fn(&str) -> String + Send + 'static) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let url = format!("http://{}", listener.local_addr().expect("local address"));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().expect("clone the stream"));
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split(' ').nth(1).unwrap_or("/").to_string();
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
                if let Some((name, value)) = h.split_once(':')
                    && name.eq_ignore_ascii_case("content-length")
                {
                    len = value.trim().parse().unwrap_or(0);
                }
            }
            let _ = reader
                .by_ref()
                .take(len as u64)
                .read_to_end(&mut Vec::new());
            let _ = stream.write_all(respond(&path).as_bytes());
        }
    });
    url
}

/// A server that answers every request with `status` and
/// `Location: <location(path)>`, as a moved server's old address does.
pub fn redirect_server_with(
    status: u16,
    location: impl Fn(&str) -> String + Send + 'static,
) -> String {
    http_server(move |path| {
        format!(
            "HTTP/1.1 {status} Redirect\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            location(path)
        )
    })
}

/// A server that answers every request with `308` to the same path on `to`.
pub fn redirect_server(to: &str) -> String {
    let to = to.trim_end_matches('/').to_string();
    redirect_server_with(308, move |path| format!("{to}{path}"))
}

/// What a [`FaultProxy`] does to requests whose path contains a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Answer `500` without passing the request on.
    Refuse,
    /// Pass the request on, then change a byte of the body it answers: the
    /// first or the last one.
    GarbleFirst,
    GarbleLast,
    /// Pass the request on, then answer `500` instead of the server's reply
    /// (a reply lost on the way back).
    LoseReply,
}

/// A local proxy in front of a sync server that can fail chosen routes, to
/// interrupt a sync part-way. Each connection serves one request.
pub struct FaultProxy {
    pub url: String,
    faults: std::sync::Arc<std::sync::Mutex<Vec<(String, Fault, usize)>>>,
    /// Routes that fail once more.
    once: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// What to do before the next request to a route goes on.
    first: std::sync::Arc<std::sync::Mutex<Option<ForRoute>>>,
}

type ForRoute = (String, Box<dyn FnOnce() + Send>);

impl FaultProxy {
    /// Refuses the next request whose path contains `route`.
    pub fn refuse_once(&self, route: &str) {
        self.once.lock().unwrap().push(route.to_string());
    }

    /// Runs `f` before the next request whose path contains `route` goes on;
    /// nothing else goes through meanwhile.
    pub fn before(&self, route: &str, f: impl FnOnce() + Send + 'static) {
        *self.first.lock().unwrap() = Some((route.to_string(), Box::new(f)));
    }

    /// Whether every [`FaultProxy::refuse_once`] took effect.
    pub fn refused(&self) -> bool {
        self.once.lock().unwrap().is_empty()
    }

    /// Fails every request whose path contains `route` (e.g. `"add-version"`).
    pub fn fail(&self, route: &str, fault: Fault) {
        self.fail_after(route, fault, 0);
    }

    /// [`FaultProxy::fail`], but the first `pass` matching requests go
    /// through untouched.
    pub fn fail_after(&self, route: &str, fault: Fault, pass: usize) {
        self.faults
            .lock()
            .unwrap()
            .push((route.to_string(), fault, pass));
    }

    /// Passes everything through again.
    pub fn heal(&self) {
        self.faults.lock().unwrap().clear();
    }
}

/// Starts a [`FaultProxy`] in front of the server at `backend`
/// (`http://host:port`, with a path or without). The proxy's URL has the
/// same path, and requests are passed on with theirs unchanged.
pub fn fault_proxy(backend: &str) -> FaultProxy {
    use std::io::{BufRead, BufReader, Read, Write};
    let rest = backend.trim_start_matches("http://").trim_end_matches('/');
    let (addr, base_path) = match rest.find('/') {
        Some(i) => (rest[..i].to_string(), &rest[i..]),
        None => (rest.to_string(), ""),
    };
    let faults: std::sync::Arc<std::sync::Mutex<Vec<(String, Fault, usize)>>> = Default::default();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let url = format!(
        "http://{}{base_path}",
        listener.local_addr().expect("local address")
    );
    let shared = faults.clone();
    let once = std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default();
    let next = once.clone();
    let first = std::sync::Arc::<std::sync::Mutex<Option<ForRoute>>>::default();
    let earlier = first.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().expect("clone the stream"));
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split(' ').nth(1).unwrap_or("/").to_string();
            let mut head = line.clone();
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                    break;
                }
                if let Some((name, value)) = h.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        len = value.trim().parse().unwrap_or(0);
                    }
                    if name.eq_ignore_ascii_case("connection") {
                        continue;
                    }
                }
                head.push_str(&h);
            }
            head.push_str("Connection: close\r\n\r\n");
            let mut body = Vec::new();
            let _ = reader.by_ref().take(len as u64).read_to_end(&mut body);
            let of_route = |f: &mut ForRoute| path.contains(f.0.as_str());
            let run = earlier.lock().unwrap().take_if(of_route);
            if let Some((_, f)) = run {
                f();
            }
            let fault = shared
                .lock()
                .unwrap()
                .iter_mut()
                .find(|(route, _, _)| path.contains(route.as_str()))
                .and_then(|(_, f, pass)| match pass {
                    0 => Some(*f),
                    n => {
                        *n -= 1;
                        None
                    }
                });
            const FAILED: &str = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let refused = {
                let mut next = next.lock().unwrap();
                let at = next.iter().position(|route| path.contains(route.as_str()));
                at.map(|at| next.remove(at))
            };
            if fault == Some(Fault::Refuse) || refused.is_some() {
                let _ = stream.write_all(FAILED.as_bytes());
                continue;
            }
            let mut reply = Vec::new();
            if let Ok(mut up) = std::net::TcpStream::connect(&addr) {
                let _ = up.write_all(head.as_bytes());
                let _ = up.write_all(&body);
                let _ = up.read_to_end(&mut reply);
            }
            if fault == Some(Fault::LoseReply) || reply.is_empty() {
                let _ = stream.write_all(FAILED.as_bytes());
            } else {
                let body = reply.windows(4).position(|w| w == b"\r\n\r\n");
                let byte = match fault {
                    Some(Fault::GarbleFirst) => body.map(|at| at + 4),
                    Some(Fault::GarbleLast) => Some(reply.len() - 1),
                    _ => None,
                };
                if let Some(byte) = byte.and_then(|n| reply.get_mut(n)) {
                    *byte ^= 1;
                }
                let _ = stream.write_all(&reply);
            }
        }
    });
    FaultProxy {
        url,
        faults,
        once,
        first,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_variable_counts_as_unset() {
        assert!(!is_set(None));
        assert!(!is_set(Some("".into())));
        assert!(is_set(Some("1".into())));
    }

    #[test]
    fn the_guard_removes_its_dir_unless_kept() {
        let base = std::env::temp_dir();
        let gone = base.join(format!("velvet-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&gone).unwrap();
        drop(DirGuard(Some(gone.clone())));
        assert!(!gone.exists());
        let kept = base.join(format!("velvet-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&kept).unwrap();
        let path = DirGuard(Some(kept.clone())).keep();
        assert!(path.exists());
        std::fs::remove_dir_all(&path).unwrap();
    }
}
