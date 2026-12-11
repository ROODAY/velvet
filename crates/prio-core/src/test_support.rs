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

/// A sync key plus the server it is used with, as tests pair them.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub url: String,
    pub client_id: uuid::Uuid,
    pub secret: [u8; 32],
}

impl Account {
    /// A new account (a freshly generated key) on the server at `url`.
    pub fn new(url: &str) -> Account {
        let k = crate::sync::SyncKey::generate(url);
        Account {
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
/// (`http://host:port`).
pub fn fault_proxy(backend: &str) -> FaultProxy {
    use std::io::{BufRead, BufReader, Read, Write};
    let addr = backend
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let faults: std::sync::Arc<std::sync::Mutex<Vec<(String, Fault)>>> = Default::default();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind a local port");
    let url = format!("http://{}", listener.local_addr().expect("local address"));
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
