//! Logs never contain client ids, endpoints or bodies. Its own test binary,
//! so the global log subscriber sees only this scenario.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use common::{Endpoint, SEGMENT, TestServer, add_version, post_raw};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use uuid::Uuid;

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

#[tokio::test(flavor = "multi_thread")]
async fn logs_hold_no_client_ids_endpoints_or_bodies() {
    let captured = Captured::default();
    let writer = captured.clone();
    // The binary's filter, at its most verbose.
    tracing_subscriber::registry()
        .with(velvet_server::log_filter(tracing::Level::TRACE))
        .with(tracing_subscriber::fmt::layer().with_writer(move || writer.clone()))
        .init();

    let push = TestServer::start(|_| {}).await;
    let ep = Endpoint::start().await;
    let client = Uuid::new_v4();
    let account = push.account(client).await;
    let (_, sender) = push.session(&account).await;
    let names = ["ok-secretpath", "gone-secretpath", "fail-secretpath"];
    let mut tokens = vec![sender.clone()];
    for name in names {
        let (_, token) = push.session(&account).await;
        assert_eq!(push.register(&token, &ep.url(name)).await, 204);
        tokens.push(token);
    }
    let body: &'static [u8] = b"segment-body-marker";
    let resp = post_raw(
        &push.s(&sender),
        &format!("add-version/{}", Uuid::nil()),
        client,
        SEGMENT,
        body,
    )
    .await;
    assert_eq!(resp.status(), 200);
    for name in names {
        ep.wait_for(name, 1).await;
    }
    ep.wait_for("fail-secretpath", 3).await;
    // A conflict, a refused endpoint and an unregister log too.
    assert_eq!(
        add_version(&push.s(&sender), client, Uuid::nil())
            .await
            .status(),
        409
    );
    assert_eq!(
        push.register(&sender, "ftp://push.example.com/secretpath")
            .await,
        400
    );
    let del = reqwest::Client::new()
        .delete(format!("{}/push/register", push.base))
        .bearer_auth(&tokens[1]);
    assert_eq!(del.send().await.unwrap().status(), 204);
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;

    let logs = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    // The capture works, and the interesting events were logged.
    for event in [
        "registered",
        "endpoint gone",
        "push failed",
        "push dropped",
        "unregistered",
    ] {
        assert!(logs.contains(event), "no {event:?} in:\n{logs}");
    }
    let lower = logs.to_lowercase();
    let mut forbidden = vec![
        client.to_string(),
        client.simple().to_string(),
        ep.base.clone(),
        ep.base.trim_start_matches("http://").to_string(),
        "secretpath".to_string(),
        "push.example.com".to_string(),
        String::from_utf8(body.to_vec()).unwrap(),
        velvet_server::PUSH_BODY.to_string(),
        common::TEST_P256DH.to_string(),
        common::TEST_AUTH.to_string(),
    ];
    forbidden.extend(tokens);
    for f in forbidden {
        assert!(!lower.contains(&f.to_lowercase()), "{f:?} in logs:\n{logs}");
    }
}
