//! The operator CLI (`velvet-server admin <command>`), run on a data directory
//! alongside a running server.

mod common;

use std::path::Path;

use common::{TestServer, WEB_URL, add_version, now_ms};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;
use velvet_server::accounts::db::{Account, SessionKind};
use velvet_server::accounts::scopes::Scopes;
use velvet_server::{Config, SignupMode};

const PASSWORD: &str = "correct horse";

/// `velvet-server admin <args>` on `dir`, with `WEB_URL` set to [`WEB_URL`]:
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
        velvet_server::admin::run(&args, &cfg, &mut out).map(|()| String::from_utf8(out).unwrap())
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

async fn account(server: &TestServer, email: &str) -> Account {
    server.db.account_by_email(email).await.unwrap().unwrap()
}

#[tokio::test]
async fn create_user_gets_a_new_client_id_and_a_link() {
    let dir = TempDir::new().unwrap();
    let out = admin(dir.path(), |_| {}, &["create-user", " Ana@Example.com "])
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
    let err = admin(dir.path(), |_| {}, &["create-user", "ANA@example.com"])
        .await
        .unwrap_err();
    assert!(err.contains("ana@example.com"), "{err}");

    let server = TestServer::start_in(dir.path(), |_| {}).await;
    let ana = account(&server, "ana@example.com").await;
    assert_eq!(ana.key_format, 2);
    assert!(!ana.email_verified);
    assert!(!ana.client_id.is_nil());

    // Signing in needs the password the link sets.
    let login = json!({ "email": "ana@example.com", "password": PASSWORD, "device_name": "phone" });
    let (status, _) = post(&server, "login", login.clone()).await;
    assert_eq!(status, 401);
    let (status, body) = post(
        &server,
        "reset/confirm",
        json!({ "token": token, "new_password": PASSWORD }),
    )
    .await;
    assert_eq!(status, 204, "{body}");
    assert!(account(&server, "ana@example.com").await.email_verified);
    let (status, body) = post(&server, "login", login).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["client_id"], json!(ana.client_id));
    assert_eq!(body["key_format"], json!(2));
}

#[tokio::test]
async fn create_user_refuses_an_overlong_address() {
    let dir = TempDir::new().unwrap();
    let long = format!("{}@example.com", "a".repeat(300));
    let err = admin(dir.path(), |_| {}, &["create-user", &long])
        .await
        .unwrap_err();
    assert!(err.contains("isn't an email address."), "{err}");
}

#[tokio::test]
async fn create_user_refuses_removed_flags() {
    let dir = TempDir::new().unwrap();
    let id = Uuid::new_v4().to_string();
    let with_client_id = ["create-user", "ana@example.com", "--client-id", &id];
    let with_taskwarrior = ["create-user", "ana@example.com", "--allow-taskwarrior"];
    for (args, flag) in [
        (&with_client_id[..], "--client-id"),
        (&with_taskwarrior[..], "--allow-taskwarrior"),
    ] {
        let err = admin(dir.path(), |_| {}, args).await.unwrap_err();
        assert!(err.contains(&format!("Unknown option {flag}.")), "{err}");
        assert!(err.contains("usage: velvet-server admin"), "{err}");
    }
    // Neither made an account.
    let out = admin(dir.path(), |_| {}, &["list"]).await.unwrap();
    assert_eq!(out, "EMAIL  VERIFIED  CLIENT ID  SESSIONS  LAST SYNC\n");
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

    let server = TestServer::start_in(dir.path(), |_| {}).await;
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
    assert_eq!(out, "EMAIL  VERIFIED  CLIENT ID  SESSIONS  LAST SYNC\n");

    for email in ["ana@example.com", "bo@example.com"] {
        admin(dir.path(), |_| {}, &["create-user", email])
            .await
            .unwrap();
    }
    let server = TestServer::start_in(dir.path(), |_| {}).await;
    let ana = account(&server, "ana@example.com").await;
    assert!(server.db.set_verified(ana.id, true).await.unwrap());
    let id = ana.client_id.to_string();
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
        ["EMAIL", "VERIFIED", "CLIENT ID", "SESSIONS", "LAST SYNC"]
    );
    assert_eq!(
        rows[1],
        [
            "ana@example.com",
            "yes",
            id.as_str(),
            "1",
            "2025-12-06 05:46 UTC"
        ]
    );
    assert_eq!(rows[2][0], "bo@example.com");
    assert_eq!(rows[2][1], "no");
    assert_eq!(rows[2][3..], ["0", "-"]);
    assert_eq!(rows.len(), 3);
}

#[tokio::test]
async fn orphans_lists_unowned_clients() {
    let dir = TempDir::new().unwrap();
    let out = admin(dir.path(), |_| {}, &["orphans"]).await.unwrap();
    assert_eq!(out, "0 orphaned client ids\n");

    // Every id has data and no owner, then some get one.
    let server = TestServer::start_in(dir.path(), |_| {}).await;
    let [owned, pending, decoy, a, b] = [(); 5].map(|()| Uuid::new_v4());
    for id in [owned, pending, decoy, a, b] {
        server.orphan(id).await;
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
    let pending = Uuid::new_v4();
    let server = TestServer::start_in(dir.path(), |_| {}).await;
    admin(dir.path(), |_| {}, &["create-user", "ana@example.com"])
        .await
        .unwrap();
    let ana = account(&server, "ana@example.com").await;
    let (session, token) = server.session(&ana).await;
    // Rows under the account's id and under a pending rotation's.
    let resp = add_version(&server.s(&token), ana.client_id, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);
    server
        .db
        .begin_rotation(ana.id, pending, session.id, now_ms())
        .await
        .unwrap();
    let resp = add_version(&server.s(&token), pending, Uuid::nil()).await;
    assert_eq!(resp.status(), 200);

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
