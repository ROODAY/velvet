//! The operator CLI (`prio-server admin <command>`), run on a data directory
//! alongside a running server.

mod common;

use std::path::Path;

use common::{StockServer, TestServer, WEB_URL, add_version, now_ms, version_id};
use prio_server::accounts::db::{Account, SessionKind};
use prio_server::accounts::scopes::Scopes;
use prio_server::{Config, SignupMode};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;

const PASSWORD: &str = "correct horse";

/// `prio-server admin <args>` on `dir`, with `WEB_URL` set to [`WEB_URL`]:
/// its output, or its error.
async fn admin(
    dir: &Path,
    tweak: impl FnOnce(&mut Config),
    args: &[&str],
) -> Result<String, String> {
    let mut cfg = Config::new(dir.to_path_buf());
    cfg.web_url = WEB_URL.to_string();
    tweak(&mut cfg);
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    // `run` drives its own runtime, so it runs off this one.
    tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        prio_server::admin::run(&args, &cfg, &mut out).map(|()| String::from_utf8(out).unwrap())
    })
    .await
    .unwrap()
}

/// The part of `out` after `prefix` up to the end of the line.
fn after<'a>(out: &'a str, prefix: &str) -> &'a str {
    let rest = out
        .strip_prefix(prefix)
        .unwrap_or_else(|| panic!("{out:?} doesn't start with {prefix:?}"));
    rest.strip_suffix('\n').unwrap_or(rest)
}

async fn post(server: &TestServer, path: &str, body: Value) -> (u16, Value) {
    let resp = reqwest::Client::new()
        .post(format!("{}/account/api/{path}", server.base))
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

/// Writes one version for `client` to `dir` the way a stock
/// `taskchampion-sync-server` 0.7.1 does, with the stock binary when it is
/// installed, else through prio-server's plain route with `ALLOW_ANY_CLIENT`.
async fn write_stock(dir: &Path, client: Uuid) -> Uuid {
    if let Some(stock) = StockServer::start(dir).await {
        let resp = add_version(&stock.url, client, Uuid::nil()).await;
        assert_eq!(resp.status(), 200);
        return version_id(&resp);
    }
    let server = TestServer::start_in(dir, |_| {}).await;
    let resp = add_version(&server.base, client, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    version_id(&resp)
}

async fn account(server: &TestServer, email: &str) -> Account {
    server.db.account_by_email(email).await.unwrap().unwrap()
}

#[tokio::test]
async fn create_user_with_existing_client_id_keeps_its_data() {
    let dir = TempDir::new().unwrap();
    let client = Uuid::new_v4();
    let version = write_stock(dir.path(), client).await;

    let id = client.to_string();
    let out = admin(
        dir.path(),
        |_| {},
        &[
            "create-user",
            " Ana@Example.com ",
            "--client-id",
            &id,
            "--allow-taskwarrior",
        ],
    )
    .await
    .unwrap();
    let token = after(
        &out,
        &format!(
            "Created ana@example.com. Set-password link (valid 7 days): {WEB_URL}/#/reset?token="
        ),
    )
    .to_string();
    assert!(!token.is_empty());

    // Another account can't take the id.
    let err = admin(
        dir.path(),
        |_| {},
        &["create-user", "bo@example.com", "--client-id", &id],
    )
    .await
    .unwrap_err();
    assert!(err.contains(&id), "{err}");

    let server = TestServer::start_in(dir.path(), |c| c.allow_any_client = false).await;
    let ana = account(&server, "ana@example.com").await;
    assert_eq!((ana.client_id, ana.key_format), (client, 1));
    assert!(ana.allow_taskwarrior);
    // The operator vouches for the address: existing builds keep syncing
    // while confirmation is on.
    assert!(ana.email_verified);
    assert!(
        server
            .db
            .account_by_email("bo@example.com")
            .await
            .unwrap()
            .is_none()
    );

    // Signing in needs the password the link sets.
    let (status, _) = post(
        &server,
        "login",
        json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "phone" }),
    )
    .await;
    assert_eq!(status, 401);
    let (status, body) = post(
        &server,
        "reset/confirm",
        json!({ "token": token, "new_password": PASSWORD }),
    )
    .await;
    assert_eq!(status, 204, "{body}");
    assert!(account(&server, "ana@example.com").await.email_verified);
    let (status, body) = post(
        &server,
        "login",
        json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "phone" }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["client_id"], json!(id));
    assert_eq!(body["key_format"], json!(1));

    // The stock data is the account's.
    let session = body["token"].as_str().unwrap();
    let resp = reqwest::Client::new()
        .get(format!(
            "{}/v1/client/get-child-version/{}",
            server.s(session),
            Uuid::nil()
        ))
        .header("X-Client-Id", &id)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(version_id(&resp), version);
    assert_eq!(&resp.bytes().await.unwrap()[..], b"opaque segment");
}

#[tokio::test]
async fn create_user_without_client_id_gets_a_new_one() {
    let dir = TempDir::new().unwrap();
    admin(dir.path(), |_| {}, &["create-user", "ana@example.com"])
        .await
        .unwrap();
    let err = admin(dir.path(), |_| {}, &["create-user", "ANA@example.com"])
        .await
        .unwrap_err();
    assert!(err.contains("ana@example.com"), "{err}");
    let server = TestServer::start_in(dir.path(), |c| c.allow_any_client = false).await;
    let ana = account(&server, "ana@example.com").await;
    assert_eq!(ana.key_format, 2);
    assert!(!ana.allow_taskwarrior);
    assert!(!ana.email_verified);
    assert!(!ana.client_id.is_nil());
}

#[tokio::test]
async fn invite_output_follows_the_mode() {
    let dir = TempDir::new().unwrap();
    let err = admin(dir.path(), |_| {}, &["invite"]).await.unwrap_err();
    assert_eq!(
        err,
        "Signup is closed. Set SIGNUP=invite or SIGNUP=open, or use create-user."
    );

    let open = admin(dir.path(), |c| c.signup = SignupMode::Open, &["invite"])
        .await
        .unwrap();
    assert_eq!(open, format!("Signup is open: {WEB_URL}/#/signup\n"));

    let invite = |c: &mut Config| c.signup = SignupMode::Invite;
    let out = admin(dir.path(), invite, &["invite"]).await.unwrap();
    after(
        &out,
        &format!("Invite link (valid 7 days): {WEB_URL}/#/signup?invite="),
    );
    let out = admin(dir.path(), invite, &["invite", "--expires", "3"])
        .await
        .unwrap();
    let code = after(
        &out,
        &format!("Invite link (valid 3 days): {WEB_URL}/#/signup?invite="),
    )
    .to_string();
    let err = admin(dir.path(), invite, &["invite", "--expires", "0"])
        .await
        .unwrap_err();
    assert!(err.contains("--expires"), "{err}");

    // The code signs up on a server in invite mode.
    let server = TestServer::start_in(dir.path(), |c| {
        c.allow_any_client = false;
        c.signup = SignupMode::Invite;
    })
    .await;
    let (status, body) = post(
        &server,
        "signup",
        json!({ "email": "ana@example.com", "password": PASSWORD, "invite": code, "device_name": "phone" }),
    )
    .await;
    assert_eq!(status, 201, "{body}");
}

#[tokio::test]
async fn reset_link_disable_and_enable() {
    let dir = TempDir::new().unwrap();
    admin(dir.path(), |_| {}, &["create-user", "ana@example.com"])
        .await
        .unwrap();
    let out = admin(dir.path(), |_| {}, &["reset-link", "Ana@example.com"])
        .await
        .unwrap();
    let token = after(
        &out,
        &format!("Reset link for ana@example.com (valid 24 hours): {WEB_URL}/#/reset?token="),
    )
    .to_string();
    let err = admin(dir.path(), |_| {}, &["reset-link", "bo@example.com"])
        .await
        .unwrap_err();
    assert!(err.contains("bo@example.com"), "{err}");

    let server = TestServer::start_in(dir.path(), |c| c.allow_any_client = false).await;
    let (status, _) = post(
        &server,
        "reset/confirm",
        json!({ "token": token, "new_password": PASSWORD }),
    )
    .await;
    assert_eq!(status, 204);

    let login = json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "phone" });
    admin(dir.path(), |_| {}, &["disable", "ana@example.com"])
        .await
        .unwrap();
    assert!(account(&server, "ana@example.com").await.disabled);
    let (status, body) = post(&server, "login", login.clone()).await;
    assert_eq!((status, &body["error"]), (403, &json!("account_disabled")));
    admin(dir.path(), |_| {}, &["enable", "ana@example.com"])
        .await
        .unwrap();
    let (status, _) = post(&server, "login", login).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn list_shows_each_account() {
    let dir = TempDir::new().unwrap();
    let out = admin(dir.path(), |_| {}, &["list"]).await.unwrap();
    assert_eq!(
        out,
        "EMAIL  VERIFIED  CLIENT ID  SESSIONS  TASKWARRIOR  LAST SYNC\n"
    );

    let client = Uuid::new_v4();
    let id = client.to_string();
    admin(
        dir.path(),
        |_| {},
        &[
            "create-user",
            "ana@example.com",
            "--client-id",
            &id,
            "--allow-taskwarrior",
        ],
    )
    .await
    .unwrap();
    admin(dir.path(), |_| {}, &["create-user", "bo@example.com"])
        .await
        .unwrap();
    let server = TestServer::start_in(dir.path(), |c| c.allow_any_client = false).await;
    let ana = account(&server, "ana@example.com").await;
    server
        .db
        .create_session(
            ana.id,
            SessionKind::Device,
            "phone",
            Scopes::ALL,
            None,
            1_765_000_000_000,
        )
        .await
        .unwrap();

    let out = admin(dir.path(), |_| {}, &["list"]).await.unwrap();
    let rows: Vec<Vec<&str>> = out
        .lines()
        .map(|l| {
            l.split("  ")
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect()
        })
        .collect();
    assert_eq!(
        rows[0],
        [
            "EMAIL",
            "VERIFIED",
            "CLIENT ID",
            "SESSIONS",
            "TASKWARRIOR",
            "LAST SYNC"
        ]
    );
    assert_eq!(
        rows[1],
        [
            "ana@example.com",
            "yes",
            id.as_str(),
            "1",
            "yes",
            "2025-12-06 05:46 UTC"
        ]
    );
    assert_eq!(rows[2][0], "bo@example.com");
    assert_eq!(rows[2][3..], ["0", "no", "-"]);
    assert_eq!(rows.len(), 3);
}

#[tokio::test]
async fn orphans_lists_unowned_clients() {
    let dir = TempDir::new().unwrap();
    let out = admin(dir.path(), |_| {}, &["orphans"]).await.unwrap();
    assert_eq!(out, "0 orphaned client ids\n");

    // Every id writes while nobody owns it (the test flag lets it).
    let server = TestServer::start_in(dir.path(), |_| {}).await;
    let [owned, pending, decoy, a, b] = [(); 5].map(|()| Uuid::new_v4());
    for id in [owned, pending, decoy, a, b] {
        assert_eq!(
            add_version(&server.base, id, Uuid::nil()).await.status(),
            200
        );
    }
    let account = server.account(owned).await;
    let (session, _) = server.session(&account).await;
    server
        .db
        .begin_rotation(account.id, pending, session.id, now_ms())
        .await
        .unwrap();
    server
        .db
        .create_decoy(decoy, "phone", now_ms())
        .await
        .unwrap();

    let mut want = [a.to_string(), b.to_string()];
    want.sort();
    let expected = format!("{}\n{}\n2 orphaned client ids\n", want[0], want[1]);
    let out = admin(dir.path(), |_| {}, &["orphans"]).await.unwrap();
    assert_eq!(out, expected);
    // Nothing was deleted.
    let out = admin(dir.path(), |_| {}, &["orphans"]).await.unwrap();
    assert_eq!(out, expected);
}

#[tokio::test]
async fn delete_requires_yes() {
    let dir = TempDir::new().unwrap();
    let client = Uuid::new_v4();
    let pending = Uuid::new_v4();
    let server = TestServer::start_in(dir.path(), |_| {}).await;
    for id in [client, pending] {
        assert_eq!(
            add_version(&server.base, id, Uuid::nil()).await.status(),
            200
        );
    }
    let id = client.to_string();
    admin(
        dir.path(),
        |_| {},
        &["create-user", "ana@example.com", "--client-id", &id],
    )
    .await
    .unwrap();
    let ana = account(&server, "ana@example.com").await;
    let (session, _) = server.session(&ana).await;
    server
        .db
        .begin_rotation(ana.id, pending, session.id, now_ms())
        .await
        .unwrap();

    let err = admin(dir.path(), |_| {}, &["delete", "ana@example.com"])
        .await
        .unwrap_err();
    assert!(err.contains("--yes"), "{err}");
    assert!(server.db.account_by_id(ana.id).await.unwrap().is_some());
    assert_eq!(
        admin(dir.path(), |_| {}, &["orphans"]).await.unwrap(),
        "0 orphaned client ids\n"
    );

    let out = admin(dir.path(), |_| {}, &["delete", "Ana@example.com", "--yes"])
        .await
        .unwrap();
    assert_eq!(out, "Deleted ana@example.com and its tasks.\n");
    assert!(server.db.account_by_id(ana.id).await.unwrap().is_none());
    // Both ids' rows went with it: nothing is left unowned.
    assert_eq!(
        admin(dir.path(), |_| {}, &["orphans"]).await.unwrap(),
        "0 orphaned client ids\n"
    );
    let err = admin(dir.path(), |_| {}, &["delete", "ana@example.com", "--yes"])
        .await
        .unwrap_err();
    assert!(err.contains("ana@example.com"), "{err}");
}
