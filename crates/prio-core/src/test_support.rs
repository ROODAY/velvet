//! Helpers shared by tests.

/// URL of the sync server used by sync tests, read from `PRIO_SYNC_URL`.
///
/// Returns `None` (after an `eprintln!`) when the variable is unset locally,
/// so the test can skip. Panics if `CI` is set and the variable is missing.
pub fn sync_url() -> Option<String> {
    match std::env::var("PRIO_SYNC_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            if std::env::var_os("CI").is_some() {
                panic!("PRIO_SYNC_URL must be set when CI is set");
            }
            eprintln!("PRIO_SYNC_URL not set; skipping sync-server test");
            None
        }
    }
}

/// A store over fresh in-memory storage, for tests.
pub async fn mem_store(
    tz: chrono_tz::Tz,
) -> crate::store::Store<taskchampion::storage::inmemory::InMemoryStorage> {
    crate::store::Store::open(taskchampion::storage::inmemory::InMemoryStorage::new(), tz)
        .await
        .expect("open in-memory store")
}

/// A "today" far in the future, so no repeat successor is hidden.
pub fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2100, 1, 1).expect("valid date")
}

/// A sync key plus the server it is used with, as tests pair them (the
/// plain route, without an account).
#[derive(Debug, Clone, PartialEq)]
pub struct LegacyAccount {
    pub url: String,
    pub client_id: uuid::Uuid,
    pub secret: [u8; 32],
}

impl LegacyAccount {
    /// A new account (a freshly generated key) on the server at `url`.
    pub fn new(url: &str) -> LegacyAccount {
        let k = crate::sync::SyncKey::generate(url);
        LegacyAccount {
            url: url.to_string(),
            client_id: k.client_id,
            secret: k.secret,
        }
    }

    pub fn key(&self) -> crate::sync::SyncKey {
        crate::sync::SyncKey {
            url: self.url.clone(),
            client_id: self.client_id,
            secret: self.secret,
        }
    }

    pub fn config(&self, avoid_snapshots: bool) -> crate::sync::SyncConfig {
        let server = crate::sync::ServerUrl::parse(&self.url).expect("test server URL is valid");
        self.key().config(&server, avoid_snapshots)
    }
}

/// A taskchampion-sync-server of its own, on a free local port with an empty
/// temporary data directory. Dropping it stops the server and removes the
/// directory.
pub struct SyncServer {
    pub url: String,
    child: std::process::Child,
    dir: std::path::PathBuf,
}

impl Drop for SyncServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Starts a fresh `taskchampion-sync-server` (from `PATH`, else
/// `~/.cargo/bin`). Returns `None` (after an `eprintln!`) when the binary is
/// missing locally, so the test can skip. Panics if `CI` is set and it is
/// missing.
pub fn spawn_sync_server() -> Option<SyncServer> {
    use std::process::{Command, Stdio};
    const BIN: &str = "taskchampion-sync-server";
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free local port")
        .port();
    let dir = std::env::temp_dir().join(format!("prio-tcss-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create the server's data dir");
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    let mut candidates = std::iter::once(std::path::PathBuf::from(BIN)).chain(home.map(|h| {
        std::path::Path::new(&h)
            .join(".cargo")
            .join("bin")
            .join(BIN)
    }));
    let child = candidates.find_map(|bin| {
        Command::new(bin)
            .arg("--listen")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--data-dir")
            .arg(&dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    });
    let Some(child) = child else {
        let _ = std::fs::remove_dir_all(&dir);
        if std::env::var_os("CI").is_some() {
            panic!("{BIN} must be installed when CI is set");
        }
        eprintln!("{BIN} not found; skipping second-server test");
        return None;
    };
    let server = SyncServer {
        url: format!("http://127.0.0.1:{port}"),
        child,
        dir,
    };
    // Wait until it accepts connections.
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while std::net::TcpStream::connect(addr).is_err() {
        assert!(
            std::time::Instant::now() < deadline,
            "{BIN} did not start listening"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Some(server)
}

/// A prio-server process of its own ([`spawn_prio_server`]), on a free local
/// port with an empty temporary `DATA_DIR`. Dropping it stops the server and
/// removes the directory.
pub struct PrioServer {
    /// `http://127.0.0.1:<port>/sync`: the base devices sync through and the
    /// account API is under.
    pub url: String,
    bin: std::path::PathBuf,
    env: Vec<(&'static str, String)>,
    child: std::process::Child,
    dir: std::path::PathBuf,
}

impl PrioServer {
    /// Runs `prio-server admin <args>` on this server's `DATA_DIR`, with the
    /// server's environment, and returns what it printed. Panics if it fails.
    pub fn admin(&self, args: &[&str]) -> String {
        let out = std::process::Command::new(&self.bin)
            .arg("admin")
            .args(args)
            .envs(self.env.iter().map(|(k, v)| (*k, v)))
            .env_remove("SMTP_URL")
            .env_remove("SMTP_FROM")
            .output()
            .expect("run prio-server admin");
        assert!(
            out.status.success(),
            "prio-server admin {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for PrioServer {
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

/// `PRIO_SERVER_BIN`, else `<workspace>/target/debug/prio-server[.exe]`.
fn prio_server_bin() -> std::path::PathBuf {
    if let Some(bin) = std::env::var_os("PRIO_SERVER_BIN").filter(|b| !b.is_empty()) {
        return bin.into();
    }
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("debug")
        .join(format!("prio-server{}", std::env::consts::EXE_SUFFIX))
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

/// Starts a fresh prio-server ([`prio_server_bin`]) with `PREFIX=/sync`,
/// open signup, no email, rate limits out of the way, and
/// `ALLOW_ANY_CLIENT` set to `allow_any_client`; returns once `/healthz`
/// answers. Returns `None` (after an `eprintln!`) when the binary is
/// missing locally, so the test can skip. Panics if `CI` is set and it is
/// missing.
///
/// The port is picked by binding and dropping a listener, so a test running
/// in parallel can take it first. A server that exits early, or a port
/// answered by another process, is retried on a new port (three tries).
pub fn spawn_prio_server(allow_any_client: bool) -> Option<PrioServer> {
    let bin = prio_server_bin();
    if !bin.is_file() {
        if std::env::var_os("CI").is_some() {
            panic!(
                "{} must exist when CI is set (cargo build -p prio-server)",
                bin.display()
            );
        }
        eprintln!(
            "{} not found (cargo build -p prio-server); skipping prio-server test",
            bin.display()
        );
        return None;
    }
    let mut why = Vec::new();
    for _ in 0..3 {
        match try_spawn_prio_server(&bin, allow_any_client) {
            Ok(server) => return Some(server),
            Err(e) => why.push(e),
        }
    }
    panic!("prio-server did not start in 3 tries:\n{}", why.join("\n"));
}

/// One try of [`spawn_prio_server`] on a fresh port. On `Err` the child is
/// stopped and its directory removed (by dropping the [`PrioServer`]).
fn try_spawn_prio_server(
    bin: &std::path::Path,
    allow_any_client: bool,
) -> Result<PrioServer, String> {
    use std::process::{Command, Stdio};
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("a free local port")
        .port();
    let dir = std::env::temp_dir().join(format!("prio-server-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create the server's data dir");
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
        ("ALLOW_ANY_CLIENT", allow_any_client.to_string()),
        // The "listening" line below is logged at info.
        ("LOG_LEVEL", "info".into()),
    ];
    let log_path = dir.join("server.log");
    let opened = std::fs::File::create(&log_path).and_then(|out| Ok((out.try_clone()?, out)));
    let (out, err) = match opened {
        Ok(files) => files,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            panic!("create the server's log: {e}");
        }
    };
    let child = match Command::new(bin)
        .envs(env.iter().map(|(k, v)| (*k, v)))
        .env_remove("SMTP_URL")
        .env_remove("SMTP_FROM")
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            panic!("start {}: {e}", bin.display());
        }
    };
    let mut server = PrioServer {
        url: format!("http://127.0.0.1:{port}/sync"),
        bin: bin.to_path_buf(),
        env,
        child,
        dir,
    };
    let log = || std::fs::read_to_string(&log_path).unwrap_or_default();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if let Ok(Some(status)) = server.child.try_wait() {
            return Err(format!("port {port}: exited ({status}):\n{}", log()));
        }
        // Only this child logs that it bound the port; then the answers are its own.
        if log().contains("prio-server listening")
            && get(port, "/healthz").is_some_and(|a| a.starts_with("HTTP/1.1 200"))
        {
            let root = get(port, "/sync/").unwrap_or_default();
            if root.starts_with("HTTP/1.1 200") && root.contains("Prio server v") {
                return Ok(server);
            }
            return Err(format!(
                "port {port}: GET /sync/ is not prio-server's:\n{root}"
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

/// A throwaway account on a [`PrioServer`], with one device session and a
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
    pub async fn new(server: &PrioServer) -> Account {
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

    /// A key format 1 account, as a migrated one is: made by `prio-server
    /// admin create-user --client-id <new id> --allow-taskwarrior` (so its
    /// address is confirmed and the plain route is on), its password set
    /// through the printed link, then signed in. For [`Account::legacy_key`].
    pub async fn legacy(server: &PrioServer) -> Account {
        Account::legacy_with(
            server,
            uuid::Uuid::new_v4(),
            crate::key::EncryptionKey::generate(),
        )
        .await
    }

    /// The same key format 1 account (client id and key, a new address) made
    /// on `server`, where it has no data yet: what a server the account moves
    /// to holds before the upload.
    pub async fn legacy_on(&self, server: &PrioServer) -> Account {
        Account::legacy_with(server, self.client_id, self.key.clone()).await
    }

    async fn legacy_with(
        server: &PrioServer,
        client_id: uuid::Uuid,
        key: crate::key::EncryptionKey,
    ) -> Account {
        let url = crate::sync::ServerUrl::parse(&server.url).expect("test server URL is valid");
        let email = Account::email();
        let printed = server.admin(&[
            "create-user",
            &email,
            "--client-id",
            &client_id.to_string(),
            "--allow-taskwarrior",
        ]);
        let token = printed
            .split("token=")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .expect("create-user prints a set-password link");
        let api = Account::api(&url);
        api.reset_confirm(token, TEST_PASSWORD)
            .await
            .expect("set the password through the link");
        let signed = api
            .login(&email, TEST_PASSWORD, "test device")
            .await
            .expect("sign in to the legacy account");
        assert_eq!(signed.client_id, client_id);
        assert_eq!(signed.key_format, crate::key::KeyFormat::Legacy);
        Account {
            server: url,
            email,
            password: TEST_PASSWORD.to_string(),
            session: signed.session,
            client_id,
            key,
            format: signed.key_format,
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

    /// Turns Allow Taskwarrior (the plain route) on.
    pub async fn with_taskwarrior(self) -> Account {
        let on = Account::api(&self.server)
            .set_taskwarrior(&self.session, true)
            .await
            .expect("turn Allow Taskwarrior on");
        assert!(on);
        self
    }

    /// The plain route's key for this account: `{url: server, client_id,
    /// secret}`. Only a key format 1 account ([`Account::legacy`]) has one;
    /// panics for another.
    pub fn legacy_key(&self) -> crate::sync::SyncKey {
        assert_eq!(
            self.format,
            crate::key::KeyFormat::Legacy,
            "legacy_key needs a key format 1 account (Account::legacy)"
        );
        let secret = self.key.secret(crate::key::KeyFormat::Legacy);
        crate::sync::SyncKey {
            url: self.server.as_str().to_string(),
            client_id: self.client_id,
            secret: secret.try_into().expect("a format 1 secret is 32 bytes"),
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
    /// Pass the request on, then answer `500` instead of the server's reply
    /// (a reply lost on the way back).
    LoseReply,
}

/// A local proxy in front of a sync server that can fail chosen routes, to
/// interrupt a sync part-way. Each connection serves one request.
pub struct FaultProxy {
    pub url: String,
    faults: std::sync::Arc<std::sync::Mutex<Vec<(String, Fault)>>>,
}

impl FaultProxy {
    /// Fails every request whose path contains `route` (e.g. `"add-version"`).
    pub fn fail(&self, route: &str, fault: Fault) {
        self.faults.lock().unwrap().push((route.to_string(), fault));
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
    let faults: std::sync::Arc<std::sync::Mutex<Vec<(String, Fault)>>> = Default::default();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let url = format!(
        "http://{}{base_path}",
        listener.local_addr().expect("local address")
    );
    let shared = faults.clone();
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
            let fault = shared
                .lock()
                .unwrap()
                .iter()
                .find(|(route, _)| path.contains(route.as_str()))
                .map(|(_, f)| *f);
            const FAILED: &str = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            if fault == Some(Fault::Refuse) {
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
                let _ = stream.write_all(&reply);
            }
        }
    });
    FaultProxy { url, faults }
}
