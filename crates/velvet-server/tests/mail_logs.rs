//! A failed send logs no address.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use common::TestServer;
use serde_json::json;
use tracing_subscriber::layer::SubscriberExt;
use velvet_server::mail::Mailer;
use velvet_server::{ManualClock, SignupMode, VelvetServer};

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

/// Fails, quoting the address as an SMTP server might.
struct Failing;

#[async_trait]
impl Mailer for Failing {
    async fn send(&self, _to: &str, _subject: &str, _body: &str) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("550 no such user Ana@Example.com here"))
    }
}

// A current-thread runtime, so the thread-local subscriber sees the spawned send.
#[tokio::test]
async fn mail_failure_logs_never_include_the_address() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_writer(move || writer.clone()));
    let _guard = tracing::subscriber::set_default(subscriber);

    let server = TestServer::start_with(
        |cfg| {
            cfg.signup = SignupMode::Open;
            cfg.smtp_url = Some("smtp://localhost:2525".into());
            cfg.smtp_from = Some("Velvet <velvet@example.com>".into());
        },
        |cfg| {
            VelvetServer::with_mailer(cfg, Arc::new(Failing), Arc::new(ManualClock::default()))
                .unwrap()
        },
    )
    .await;
    let resp = reqwest::Client::new()
        .post(format!("{}/account/api/signup", server.base))
        .header("Content-Type", "application/json")
        .body(
            json!({ "email": "Ana@Example.com", "password": "correct horse", "device_name": "phone" })
                .to_string(),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 201);

    let deadline = Instant::now() + Duration::from_secs(10);
    let log = loop {
        let log = String::from_utf8_lossy(&captured.0.lock().unwrap()).to_string();
        if log.contains("sending email failed") {
            break log;
        }
        assert!(Instant::now() < deadline, "no failure logged: {log}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert!(log.contains("<recipient>"), "{log}");
    assert!(!log.to_lowercase().contains("ana@example.com"), "{log}");
}
