//! The account API client against a real prio-server (`target/debug/prio-server`,
//! or `PRIO_SERVER_BIN`). Skipped locally when the binary is missing.
#![cfg(all(not(target_arch = "wasm32"), feature = "native"))]

use prio_core::PrioError;
use prio_core::account::{AccountApi, ReqwestHttp, TokenExpiry};
use prio_core::key::KeyFormat;
use prio_core::sync::{ServerUrl, Session};
use prio_core::test_support::{Account, PrioServer, spawn_prio_server};

const PASSWORD: &str = "correct horse battery staple";

fn api(server: &PrioServer) -> AccountApi<ReqwestHttp> {
    let url = ServerUrl::parse(&server.url).unwrap();
    AccountApi::new(url, ReqwestHttp::new().unwrap())
}

fn email() -> String {
    format!("t-{}@example.test", uuid::Uuid::new_v4())
}

/// The `Account` error's status and code, or a panic naming what came back.
fn code<T: std::fmt::Debug>(r: prio_core::Result<T>) -> (u16, String, String) {
    match r {
        Err(PrioError::Account {
            status,
            code,
            message,
        }) => (status, code, message),
        other => panic!("expected an account error, got {other:?}"),
    }
}

#[tokio::test]
async fn info_signup_login_me() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let api = api(&server);
    let info = api.info().await.unwrap();
    assert_eq!(info.signup, "open");
    assert!(!info.smtp);
    assert!(!info.email_confirmation);
    assert!(!info.version.is_empty());

    let email = email();
    let up = api.signup(&email, PASSWORD, "laptop", None).await.unwrap();
    assert_eq!(up.key_format, KeyFormat::Raw);
    let me = api.me(&up.session).await.unwrap();
    assert_eq!(me.email, email);
    assert_eq!(me.client_id, up.client_id);
    assert_eq!(me.key_format, 2);
    assert!(!me.allow_taskwarrior);

    let in_ = api.login(&email, PASSWORD, "phone").await.unwrap();
    assert_eq!(in_.client_id, up.client_id);
    assert_eq!(in_.key_format, KeyFormat::Raw);
    assert_ne!(in_.session, up.session);
    assert_eq!(api.me(&in_.session).await.unwrap().email, email);
}

#[tokio::test]
async fn wrong_password_and_unknown_email_are_the_same_error() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let api = api(&server);
    let email = email();
    api.signup(&email, PASSWORD, "laptop", None).await.unwrap();
    let wrong = code(api.login(&email, "not the password", "x").await);
    let unknown = code(api.login("nobody@example.test", PASSWORD, "x").await);
    assert_eq!((wrong.0, wrong.1.as_str()), (401, "wrong_credentials"));
    assert_eq!(wrong, unknown);
}

#[tokio::test]
async fn logout_then_me_is_signed_out() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    api.logout(&account.session).await.unwrap();
    assert_eq!(
        api.me(&account.session).await.unwrap_err(),
        PrioError::SignedOut
    );
}

#[tokio::test]
async fn tokens_and_scopes() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    let sync_only = api
        .create_token(
            &account.session,
            "agent",
            &["sync".to_string()],
            TokenExpiry::Never,
        )
        .await
        .unwrap();
    let (status, c, message) = code(api.me(&sync_only.token).await);
    assert_eq!((status, c.as_str()), (403, "missing_scope"));
    assert_eq!(message, "this token lacks the account:read scope");

    let reader = api
        .create_token(
            &account.session,
            "reader",
            &["account:read".to_string()],
            TokenExpiry::Days(30),
        )
        .await
        .unwrap();
    assert_ne!(reader.id, sync_only.id);
    let me = api.me(&reader.token).await.unwrap();
    assert_eq!(me.client_id, account.client_id);
    let listed = api.sessions(&reader.token).await.unwrap();
    let mine = listed.iter().find(|s| s.id == reader.id).unwrap();
    assert_eq!(mine.kind, "token");
    // A token always has `sync` too.
    assert_eq!(mine.scopes, vec!["account:read", "sync"]);
    assert!(mine.current);
    assert!(mine.expires_ms.is_some());

    // A time in the past is refused by the server.
    let (status, c, _) = code(
        api.create_token(
            &account.session,
            "late",
            &["sync".to_string()],
            TokenExpiry::At(1),
        )
        .await,
    );
    assert_eq!((status, c.as_str()), (400, "expires_invalid"));
}

#[tokio::test]
async fn sessions_list_and_revoke() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let other = account.device().await;
    let api = api(&server);
    let list = api.sessions(&account.session).await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|s| s.kind == "device"));
    let current: Vec<_> = list.iter().filter(|s| s.current).collect();
    assert_eq!(current.len(), 1);
    let other_id = list.iter().find(|s| !s.current).unwrap().id;

    api.revoke(&account.session, other_id).await.unwrap();
    assert_eq!(
        api.me(&other.session).await.unwrap_err(),
        PrioError::SignedOut
    );
    assert_eq!(api.sessions(&account.session).await.unwrap().len(), 1);
    let (status, c, _) = code(api.revoke(&account.session, other_id).await);
    assert_eq!((status, c.as_str()), (404, "not_found"));
}

#[tokio::test]
async fn pair_and_redeem_once() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    let grant = api.pair(&account.session).await.unwrap();
    assert!(grant.expires_ms > 0);
    let paired = api.redeem(&grant.grant, "phone").await.unwrap();
    assert_eq!(paired.client_id, account.client_id);
    assert_eq!(paired.key_format, KeyFormat::Raw);
    api.me(&paired.session).await.unwrap();
    let (status, c, _) = code(api.redeem(&grant.grant, "tablet").await);
    assert_eq!((status, c.as_str()), (400, "grant_invalid"));
}

#[tokio::test]
async fn password_change_revokes_listed_sessions() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let listed = account.device().await;
    let kept = account.device().await;
    let api = api(&server);
    let sessions = api.sessions(&listed.session).await.unwrap();
    let listed_id = sessions.iter().find(|s| s.current).unwrap().id;
    let new = "a different long password";

    let (status, c, _) = code(
        api.change_password(&account.session, "wrong password", new, &[listed_id])
            .await,
    );
    assert_eq!((status, c.as_str()), (401, "wrong_password"));

    api.change_password(&account.session, PASSWORD, new, &[listed_id])
        .await
        .unwrap();
    assert_eq!(
        api.me(&listed.session).await.unwrap_err(),
        PrioError::SignedOut
    );
    api.me(&kept.session).await.unwrap();
    api.me(&account.session).await.unwrap();
    api.login(&account.email, new, "x").await.unwrap();
    let (_, c, _) = code(api.login(&account.email, PASSWORD, "x").await);
    assert_eq!(c, "wrong_credentials");
}

#[tokio::test]
async fn taskwarrior_switch_round_trips() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    assert!(api.set_taskwarrior(&account.session, true).await.unwrap());
    assert!(api.me(&account.session).await.unwrap().allow_taskwarrior);
    assert!(!api.set_taskwarrior(&account.session, false).await.unwrap());
    assert!(!api.me(&account.session).await.unwrap().allow_taskwarrior);
    let account = account.with_taskwarrior().await;
    assert!(api.me(&account.session).await.unwrap().allow_taskwarrior);
}

#[tokio::test]
async fn rotation_calls() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    let pending = api.rotate_begin(&account.session, PASSWORD).await.unwrap();
    assert_ne!(pending, account.client_id);
    let (status, c, _) = code(api.rotate_commit(&account.session, PASSWORD).await);
    assert_eq!((status, c.as_str()), (409, "rotation_incomplete"));
    api.rotate_abort(&account.session, PASSWORD).await.unwrap();
    let (status, c, _) = code(api.rotate_commit(&account.session, PASSWORD).await);
    assert_eq!((status, c.as_str()), (409, "no_rotation"));
    let (_, c, _) = code(api.rotate_begin(&account.session, "wrong password").await);
    assert_eq!(c, "wrong_password");
}

#[tokio::test]
async fn check_password_accepts_the_right_password() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    api(&server)
        .check_password(&account.session, PASSWORD)
        .await
        .unwrap();
}

#[tokio::test]
async fn check_password_wrong_is_an_account_error() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let (status, c, _) = code(
        api(&server)
            .check_password(&account.session, "not the password")
            .await,
    );
    assert_eq!((status, c.as_str()), (401, "wrong_password"));
}

#[tokio::test]
async fn delete_account_signs_out() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    let (_, c, _) = code(api.delete_account(&account.session, "wrong password").await);
    assert_eq!(c, "wrong_password");
    api.delete_account(&account.session, PASSWORD)
        .await
        .unwrap();
    assert_eq!(
        api.me(&account.session).await.unwrap_err(),
        PrioError::SignedOut
    );
    let (_, c, _) = code(api.login(&account.email, PASSWORD, "x").await);
    assert_eq!(c, "wrong_credentials");
}

#[tokio::test]
async fn email_calls_are_accepted() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let account = Account::new(&server).await;
    let api = api(&server);
    api.verify_resend(&account.session).await.unwrap();
    api.reset_request(&account.email).await.unwrap();
    api.reset_request("nobody@example.test").await.unwrap();
}

#[tokio::test]
async fn unreachable_server_is_sync_unreachable() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = ServerUrl::parse(&format!("http://127.0.0.1:{port}/sync")).unwrap();
    let api = AccountApi::new(url, ReqwestHttp::new().unwrap());
    assert!(matches!(
        api.info().await,
        Err(PrioError::SyncUnreachable(_))
    ));
    let session = Session::new("A".repeat(43)).unwrap();
    match api.me(&session).await {
        Err(PrioError::SyncUnreachable(m)) => assert!(!m.contains(&"A".repeat(43)), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn test_accounts_are_seeded() {
    let Some(server) = spawn_prio_server(false) else {
        return;
    };
    let api = api(&server);
    let account = Account::new(&server).await;
    assert!(account.email.starts_with("t-") && account.email.ends_with("@example.test"));
    assert_eq!(account.password, PASSWORD);
    assert_eq!(account.format, KeyFormat::Raw);
    assert_eq!(account.server.as_str(), server.url);
    let cfg = account.config(true);
    assert_eq!(
        cfg.url,
        format!("{}/s/{}", server.url, account.session.as_str())
    );
    assert_eq!(cfg.client_id, account.client_id);
    assert_eq!(cfg.secret, account.key.secret(KeyFormat::Raw));
    assert!(cfg.avoid_snapshots);

    let device = account.device().await;
    assert_ne!(device.session, account.session);
    assert_eq!(device.client_id, account.client_id);
    assert_eq!(device.key, account.key);

    let legacy = Account::legacy(&server).await;
    assert_eq!(legacy.format, KeyFormat::Legacy);
    let me = api.me(&legacy.session).await.unwrap();
    assert_eq!(me.key_format, 1);
    assert!(me.email_verified);
    assert!(me.allow_taskwarrior);
    assert_eq!(me.client_id, legacy.client_id);
    let key = legacy.legacy_key();
    assert_eq!(key.url, server.url);
    assert_eq!(key.client_id, legacy.client_id);
    assert_eq!(key.secret.to_vec(), legacy.key.secret(KeyFormat::Legacy));
}
