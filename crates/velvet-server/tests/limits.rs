//! Bounded memory: password hashing and sync writes wait for permits and
//! answer `503 busy` when none comes free in time.

mod common;

use std::time::{Duration, Instant};

use common::{SEGMENT, TestServer, add_version};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use uuid::Uuid;

const MIB: usize = 1024 * 1024;
const PASSWORD: &str = "correct horse";

async fn login(server: &TestServer) -> reqwest::Response {
    login_as(server, "nobody@example.com").await
}

async fn login_as(server: &TestServer, email: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{}/account/api/login", server.base))
        .header("Content-Type", "application/json")
        .body(json!({ "email": email, "password": PASSWORD, "device_name": "x" }).to_string())
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn hashing_waits_for_a_permit_then_answers_503() {
    let server = TestServer::start(|c| {
        c.limits.hash_concurrency = 1;
        c.limits.permit_wait = Duration::from_millis(600);
    })
    .await;

    // The only permit is held for less than the wait: the login waits it out.
    server
        .service
        .hold_hash_permit(Duration::from_millis(300))
        .await;
    let start = Instant::now();
    let resp = login(&server).await;
    assert_ne!(resp.status(), 503);
    assert!(
        start.elapsed() >= Duration::from_millis(200),
        "{:?}",
        start.elapsed()
    );

    // Held past the wait: busy.
    server
        .service
        .hold_hash_permit(Duration::from_secs(3))
        .await;
    let resp = login(&server).await;
    assert_eq!(resp.status(), 503);
    assert_eq!(resp.headers()["retry-after"], "5");
    let body: serde_json::Value = serde_json::from_slice(&resp.bytes().await.unwrap()).unwrap();
    assert_eq!(body["error"], "busy");
}

/// So the limiter never keeps the text a caller sends as an address.
#[tokio::test]
async fn invalid_and_overlong_login_addresses_share_one_limit() {
    let server = TestServer::start(|c| c.limits.rate_login_per_min = 3).await;
    let long = format!("{}@example.com", "a".repeat(300));
    for email in ["not an address", "another", &long] {
        assert_eq!(login_as(&server, email).await.status(), 401, "{email}");
    }
    assert_eq!(login_as(&server, "a third").await.status(), 429);
    assert_eq!(login(&server).await.status(), 401);
}

/// The host and path prefix of a session route's base URL.
fn split(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    (host.to_string(), format!("/{path}"))
}

/// Starts `POST add-version` on a raw socket and sends `first` of the body,
/// so the server holds the write's permits until the rest follows. With
/// `declared` the body has that `Content-Length`; without, it is chunked.
async fn begin_write(base: &str, client: Uuid, declared: Option<usize>, first: usize) -> TcpStream {
    let (host, path) = split(base);
    let mut sock = TcpStream::connect(&host).await.unwrap();
    let framing = match declared {
        Some(n) => format!("Content-Length: {n}"),
        None => "Transfer-Encoding: chunked".to_string(),
    };
    let head = format!(
        "POST {path}/v1/client/add-version/{} HTTP/1.1\r\nHost: {host}\r\n\
         X-Client-Id: {client}\r\nContent-Type: {SEGMENT}\r\n{framing}\r\n\r\n",
        Uuid::nil()
    );
    sock.write_all(head.as_bytes()).await.unwrap();
    send(&mut sock, declared.is_none(), first).await;
    // Let the server take its permits.
    tokio::time::sleep(Duration::from_millis(300)).await;
    sock
}

async fn send(sock: &mut TcpStream, chunked: bool, n: usize) {
    if chunked {
        sock.write_all(format!("{n:x}\r\n").as_bytes())
            .await
            .unwrap();
    }
    sock.write_all(&vec![b'x'; n]).await.unwrap();
    if chunked {
        sock.write_all(b"\r\n").await.unwrap();
    }
}

/// Sends the rest and returns the response's status line.
async fn finish(mut sock: TcpStream, chunked: bool, rest: usize) -> String {
    if chunked {
        send(&mut sock, true, rest).await;
        sock.write_all(b"0\r\n\r\n").await.unwrap();
    } else {
        send(&mut sock, false, rest).await;
    }
    read_head(&mut sock)
        .await
        .lines()
        .next()
        .unwrap()
        .to_string()
}

async fn read_head(sock: &mut TcpStream) -> String {
    let mut out = Vec::new();
    let mut buf = [0u8; 1024];
    while !out.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = sock.read(&mut buf).await.unwrap();
        assert!(n > 0, "closed early");
        out.extend_from_slice(&buf[..n]);
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Declares a write of `len` bytes without sending any, and returns the
/// response head (the server answers `503` before reading the body).
async fn probe(base: &str, client: Uuid, len: usize) -> String {
    let mut sock = begin_write(base, client, Some(len), 0).await;
    read_head(&mut sock).await
}

async fn sized(base: &str, client: Uuid, len: usize) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{base}/v1/client/add-version/{}", Uuid::nil()))
        .header("X-Client-Id", client.to_string())
        .header("Content-Type", SEGMENT)
        .body(vec![b'x'; len])
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn sync_writes_share_the_memory_budget() {
    let server = TestServer::start(|c| {
        c.limits.sync_write_budget_mib = 2;
        c.limits.permit_wait = Duration::from_millis(400);
    })
    .await;
    let (base, client) = server.syncing().await;

    // 3 MiB is capped at the 2 MiB budget and accepted alone.
    let resp = sized(&base, client, 3 * MIB).await;
    assert_eq!(resp.status(), 200);

    // A 2 MiB write, half sent, holds the whole budget.
    let (base2, client2) = server.syncing().await;
    let first = begin_write(&base2, client2, Some(2 * MIB), MIB).await;
    let (base3, client3) = server.syncing().await;
    let head = probe(&base3, client3, 2 * MIB).await.to_lowercase();
    assert!(head.starts_with("http/1.1 503"), "{head}");
    assert!(head.contains("retry-after: 5"), "{head}");

    // Once the first is done the budget is free again.
    assert!(finish(first, false, MIB).await.contains("200"));
    let resp = sized(&base3, client3, 2 * MIB).await;
    assert_eq!(resp.status(), 200);

    // add-version of a small write still takes a permit and succeeds alone.
    let resp = add_version(&base3, client3, Uuid::nil()).await;
    assert!(resp.status() == 200 || resp.status() == 409);
}

#[tokio::test]
async fn a_chunked_write_takes_the_whole_budget() {
    let server = TestServer::start(|c| {
        c.limits.sync_write_budget_mib = 4;
        c.limits.permit_wait = Duration::from_millis(400);
    })
    .await;
    let (base, client) = server.syncing().await;
    let first = begin_write(&base, client, None, 1000).await;

    // Even a 1 MiB write finds nothing left.
    let (base2, client2) = server.syncing().await;
    let head = probe(&base2, client2, MIB).await;
    assert!(head.starts_with("HTTP/1.1 503"), "{head}");

    assert!(finish(first, true, 1000).await.contains("200"));
    assert_eq!(sized(&base2, client2, MIB).await.status(), 200);
}

#[tokio::test]
async fn a_dropped_login_keeps_its_permit_until_the_hash_ends() {
    // A costly hash, so it outlasts the dropped request.
    let server = TestServer::start(|c| {
        c.limits.hash_concurrency = 1;
        c.limits.argon2_m_kib = 262_144;
        c.limits.permit_wait = Duration::from_millis(30);
    })
    .await;
    let dropped = reqwest::Client::new()
        .post(format!("{}/account/api/login", server.base))
        .timeout(Duration::from_millis(30))
        .header("Content-Type", "application/json")
        .body(
            json!({ "email": "nobody@example.com", "password": PASSWORD, "device_name": "x" })
                .to_string(),
        )
        .send()
        .await;
    assert!(dropped.is_err(), "the login was meant to time out");
    // The request is gone, its Argon2 run is not: no permit is free.
    let resp = login(&server).await;
    assert_eq!(resp.status(), 503);
}
