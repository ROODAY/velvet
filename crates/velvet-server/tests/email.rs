//! Email: verification and reset links, and "confirm before sync" with
//! decoy sessions for taken addresses.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{TestServer, WEB_URL, add_version, now_ms};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;
use velvet_server::accounts::db::EmailPurpose;
use velvet_server::mail::{Mail, MemoryMailer};
use velvet_server::{Config, DB_FILE, ManualClock, SignupMode, VelvetServer};

const PASSWORD: &str = "correct horse";
const NEW_PASSWORD: &str = "battery staple";
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const VERIFY_SUBJECT: &str = "Confirm your Velvet email address";
const RESET_SUBJECT: &str = "Reset your Velvet password";
const NOTICE_SUBJECT: &str = "Someone tried to sign up for Velvet with your address";
const NOTICE_BODY: &str = "If it was you, sign in instead. If it wasn't, ignore this email.";

/// A server with open signup, a memory mailer and a movable clock.
struct Mailing {
    server: TestServer,
    mailer: Arc<MemoryMailer>,
    clock: Arc<ManualClock>,
}

impl Mailing {
    /// Mails sent so far, after giving background sends a moment.
    async fn sent(&self) -> Vec<Mail> {
        tokio::time::sleep(Duration::from_millis(200)).await;
        self.mailer.sent()
    }

    /// Waits until at least `n` mails are sent; panics after 10 s.
    async fn wait_for(&self, n: usize) -> Vec<Mail> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let sent = self.mailer.sent();
            if sent.len() >= n {
                return sent;
            }
            assert!(
                Instant::now() < deadline,
                "{} mails, wanted {n}",
                sent.len()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The token in the last mail to `to` with `subject`.
    async fn token_mailed(&self, to: &str, subject: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let found = self
                .mailer
                .sent()
                .into_iter()
                .rev()
                .find(|m| m.to == to && m.subject == subject);
            if let Some(m) = found {
                return token_in(&m.body);
            }
            assert!(Instant::now() < deadline, "no {subject:?} mail to {to}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// `smtp`: SMTP settings present. `confirm`: `REQUIRE_EMAIL_CONFIRMATION`.
async fn mailing(smtp: bool, confirm: bool) -> Mailing {
    mailing_with(None, smtp, confirm).await
}

/// [`mailing`], on `data_dir` if given.
async fn mailing_with(data_dir: Option<&Path>, smtp: bool, confirm: bool) -> Mailing {
    let mailer = Arc::new(MemoryMailer::default());
    let clock = Arc::new(ManualClock::default());
    let (m, c) = (mailer.clone(), clock.clone());
    let tweak = move |cfg: &mut Config| {
        cfg.signup = SignupMode::Open;
        cfg.limits.rate_signup_per_hour = 100;
        if smtp {
            cfg.smtp_url = Some("smtp://localhost:2525".into());
            cfg.smtp_from = Some("Velvet <velvet@example.com>".into());
        }
        cfg.limits.require_email_confirmation = confirm;
    };
    let build = move |cfg| VelvetServer::with_mailer(cfg, m, c).unwrap();
    let server = match data_dir {
        Some(dir) => TestServer::start_built(dir, tweak, build).await,
        None => TestServer::start_with(tweak, build).await,
    };
    Mailing {
        server,
        mailer,
        clock,
    }
}

/// The `token=` value in a mail body.
fn token_in(body: &str) -> String {
    let at = body.find("token=").expect("a link with a token") + "token=".len();
    body[at..]
        .split(|c: char| c.is_whitespace())
        .next()
        .unwrap()
        .to_string()
}

struct Answer {
    status: u16,
    body: Value,
}

impl Answer {
    fn error(&self) -> &str {
        self.body["error"].as_str().unwrap_or("")
    }
}

async fn answer(resp: reqwest::Response) -> Answer {
    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    Answer { status, body }
}

async fn get(server: &TestServer, path: &str, token: Option<&str>) -> Answer {
    let mut req = reqwest::Client::new().get(format!("{}/account/api/{path}", server.base));
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    answer(req.send().await.unwrap()).await
}

async fn post(server: &TestServer, path: &str, token: Option<&str>, body: Value) -> Answer {
    let mut req = reqwest::Client::new()
        .post(format!("{}/account/api/{path}", server.base))
        .header("Content-Type", "application/json")
        .body(body.to_string());
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    answer(req.send().await.unwrap()).await
}

async fn signup(server: &TestServer, email: &str) -> Answer {
    post(
        server,
        "signup",
        None,
        json!({ "email": email, "password": PASSWORD, "device_name": "phone" }),
    )
    .await
}

async fn login(server: &TestServer, email: &str, password: &str) -> Answer {
    post(
        server,
        "login",
        None,
        json!({ "email": email, "password": password, "device_name": "laptop" }),
    )
    .await
}

fn token_of(a: &Answer) -> String {
    a.body["token"].as_str().unwrap().to_string()
}

fn client_of(a: &Answer) -> Uuid {
    Uuid::parse_str(a.body["client_id"].as_str().unwrap()).unwrap()
}

/// An add-version on the session route: status and error code.
async fn sync(server: &TestServer, token: &str, client: Uuid) -> Answer {
    answer(add_version(&server.s(token), client, Uuid::nil()).await).await
}

async fn verify(server: &TestServer, token: &str) -> Answer {
    post(server, "verify", None, json!({ "token": token })).await
}

async fn reset_request(server: &TestServer, email: &str) -> Answer {
    post(server, "reset/request", None, json!({ "email": email })).await
}

async fn reset_confirm(server: &TestServer, token: &str, new_password: &str) -> Answer {
    post(
        server,
        "reset/confirm",
        None,
        json!({ "token": token, "new_password": new_password }),
    )
    .await
}

/// An account made in the database (no usable password), verified or not.
/// Returns its id.
async fn account(server: &TestServer, email: &str, verified: bool) -> i64 {
    let a = server
        .db
        .create_account(email, "x", Uuid::new_v4(), now_ms())
        .await
        .unwrap();
    server.db.set_verified(a.id, verified).await.unwrap();
    a.id
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_sends_a_verification_link_when_smtp_is_set() {
    let m = mailing(true, true).await;
    let made = signup(&m.server, "Ana@Example.com ").await;
    assert_eq!(made.status, 201, "{}", made.body);
    let sent = m.wait_for(1).await;
    assert_eq!(sent.len(), 1);
    let mail = &sent[0];
    assert_eq!(mail.to, "ana@example.com");
    assert_eq!(mail.subject, VERIFY_SUBJECT);
    let link = format!("{WEB_URL}/#/verify?token=");
    assert!(mail.body.contains(&link), "{}", mail.body);
    assert!(
        mail.body
            .trim_end()
            .ends_with("If this wasn't you, ignore this email."),
        "{}",
        mail.body
    );
    assert_eq!(token_in(&mail.body).len(), 43);
}

#[tokio::test(flavor = "multi_thread")]
async fn unconfirmed_sessions_cannot_sync_until_the_link_is_opened() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let made = signup(s, "ana@example.com").await;
    assert_eq!(made.status, 201, "{}", made.body);
    let (token, client) = (token_of(&made), client_of(&made));

    let refused = sync(s, &token, client).await;
    assert_eq!(
        (refused.status, refused.error()),
        (403, "email_unconfirmed")
    );
    let me = get(s, "me", Some(&token)).await;
    assert_eq!((me.status, me.error()), (403, "email_unconfirmed"));
    // Resending is allowed (and mails a new link).
    let resent = post(s, "verify/resend", Some(&token), json!({})).await;
    assert_eq!(resent.status, 202, "{}", resent.body);
    m.wait_for(2).await;

    let link = m.token_mailed("ana@example.com", VERIFY_SUBJECT).await;
    assert_eq!(verify(s, &link).await.status, 204);
    let again = verify(s, &link).await;
    assert_eq!((again.status, again.error()), (400, "token_invalid"));
    assert_eq!(verify(s, "not-a-token").await.error(), "token_invalid");

    // The same session now syncs.
    assert_eq!(sync(s, &token, client).await.status, 200);
    let me = get(s, "me", Some(&token)).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.body["email_verified"], json!(true));
}

#[tokio::test(flavor = "multi_thread")]
async fn decoy_signups_answer_a_random_uid() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let real = signup(s, "ana@example.com").await;
    assert_eq!(real.status, 201, "{}", real.body);
    let uid = |a: &Answer| Uuid::parse_str(a.body["uid"].as_str().unwrap()).unwrap();
    let (one, two) = (
        signup(s, "ana@example.com").await,
        signup(s, "ana@example.com").await,
    );
    assert_eq!((one.status, two.status), (201, 201));
    let all = [uid(&real), uid(&one), uid(&two)];
    assert!(
        all[0] != all[1] && all[0] != all[2] && all[1] != all[2],
        "{all:?}"
    );
}

/// Both hash a password: the same timing class. The fastest of several, since
/// a busy machine makes any one of them slow.
#[tokio::test(flavor = "multi_thread")]
async fn signup_for_a_taken_address_takes_as_long() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let took = async |email: &str| {
        let started = Instant::now();
        let made = signup(s, email).await;
        assert_eq!(made.status, 201, "{}", made.body);
        started.elapsed()
    };
    took("ana@example.com").await;
    let link = m.token_mailed("ana@example.com", VERIFY_SUBJECT).await;
    assert_eq!(verify(s, &link).await.status, 204);
    let (mut real, mut decoy) = (Duration::MAX, Duration::MAX);
    for i in 0..5 {
        real = real.min(took(&format!("new{i}@example.com")).await);
        decoy = decoy.min(took("ana@example.com").await);
    }
    assert!(
        decoy * 3 >= real && decoy <= real * 3,
        "real {real:?}, decoy {decoy:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_for_a_taken_address_looks_identical() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let real = signup(s, "ana@example.com").await;
    assert_eq!(real.status, 201, "{}", real.body);
    let link = m.token_mailed("ana@example.com", VERIFY_SUBJECT).await;
    assert_eq!(verify(s, &link).await.status, 204);

    let decoy = signup(s, "Ana@example.com").await;
    assert_eq!(decoy.status, real.status, "{}", decoy.body);
    let keys = |a: &Answer| {
        let mut k: Vec<String> = a.body.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&decoy), keys(&real));
    assert_eq!(decoy.body["key_format"], real.body["key_format"]);
    assert_eq!(token_of(&decoy).len(), token_of(&real).len());
    let decoy_client = client_of(&decoy);
    assert_ne!(decoy_client, client_of(&real));

    // The decoy can't sync or use the account API, whatever id it names.
    let decoy_token = token_of(&decoy);
    for client in [decoy_client, client_of(&real)] {
        let r = sync(s, &decoy_token, client).await;
        assert_eq!((r.status, r.error()), (403, "email_unconfirmed"));
    }
    let me = get(s, "me", Some(&decoy_token)).await;
    assert_eq!((me.status, me.error()), (403, "email_unconfirmed"));
    // Resend answers as for a real account but mails nothing.
    let resent = post(s, "verify/resend", Some(&decoy_token), json!({})).await;
    assert_eq!(resent.status, 202);

    // A second try the same day: no second notice.
    let second = signup(s, "ana@example.com").await;
    assert_eq!(second.status, 201);
    let sent = m.sent().await;
    let notices: Vec<&Mail> = sent
        .iter()
        .filter(|m| m.subject == NOTICE_SUBJECT)
        .collect();
    assert_eq!(notices.len(), 1, "{sent:?}");
    assert_eq!(notices[0].to, "ana@example.com");
    assert_eq!(notices[0].body.trim_end(), NOTICE_BODY);
    // The one verification mail and the one notice.
    assert_eq!(sent.len(), 2, "{sent:?}");

    // Still refused a day later (until swept).
    m.clock.advance(DAY);
    let r = sync(s, &decoy_token, decoy_client).await;
    assert_eq!((r.status, r.error()), (403, "email_unconfirmed"));
    // Logout works for a decoy.
    assert_eq!(
        post(s, "logout", Some(&decoy_token), json!({}))
            .await
            .status,
        204
    );
    let r = sync(s, &decoy_token, decoy_client).await;
    assert_eq!((r.status, r.error()), (401, "signed_out"));
}

#[tokio::test(flavor = "multi_thread")]
async fn login_to_an_unconfirmed_account_looks_like_a_wrong_password() {
    let m = mailing(true, true).await;
    let s = &m.server;
    assert_eq!(signup(s, "ana@example.com").await.status, 201);
    let right = login(s, "ana@example.com", PASSWORD).await;
    let wrong = login(s, "ana@example.com", "wrong password").await;
    assert_eq!((right.status, right.error()), (401, "wrong_credentials"));
    assert_eq!(right.body, wrong.body);

    let link = m.token_mailed("ana@example.com", VERIFY_SUBJECT).await;
    assert_eq!(verify(s, &link).await.status, 204);
    assert_eq!(login(s, "ana@example.com", PASSWORD).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decoy_signup_uses_up_the_invite() {
    let mailer = Arc::new(MemoryMailer::default());
    let clock = Arc::new(ManualClock::default());
    let (m, c) = (mailer.clone(), clock.clone());
    let s = TestServer::start_with(
        |cfg| {
            cfg.signup = SignupMode::Invite;
            cfg.smtp_url = Some("smtp://localhost:2525".into());
            cfg.smtp_from = Some("Velvet <velvet@example.com>".into());
            cfg.limits.require_email_confirmation = true;
        },
        move |cfg| VelvetServer::with_mailer(cfg, m, c).unwrap(),
    )
    .await;
    let invite = || async {
        s.db.create_invite(None, now_ms() + 60_000, now_ms())
            .await
            .unwrap()
            .1
    };
    let with = |invite: &str| json!({ "email": "ana@example.com", "password": PASSWORD, "invite": invite, "device_name": "phone" });
    let first = invite().await;
    assert_eq!(post(&s, "signup", None, with(&first)).await.status, 201);
    let second = invite().await;
    let decoy = post(&s, "signup", None, with(&second)).await;
    assert_eq!(decoy.status, 201, "{}", decoy.body);
    let again = post(&s, "signup", None, with(&second)).await;
    assert_eq!((again.status, again.error()), (403, "invite_invalid"));
}

#[tokio::test(flavor = "multi_thread")]
async fn confirmation_off_or_no_smtp_keeps_409_email_taken() {
    for (smtp, confirm) in [(true, false), (false, true), (false, false)] {
        let m = mailing(smtp, confirm).await;
        let s = &m.server;
        let made = signup(s, "ana@example.com").await;
        assert_eq!(made.status, 201, "{}", made.body);
        let taken = signup(s, "ana@example.com").await;
        assert_eq!((taken.status, taken.error()), (409, "email_taken"));
        // Unverified accounts sync and sign in normally.
        assert_eq!(
            sync(s, &token_of(&made), client_of(&made)).await.status,
            200,
            "smtp {smtp}, confirm {confirm}"
        );
        assert_eq!(login(s, "ana@example.com", PASSWORD).await.status, 200);
        assert_eq!(get(s, "me", Some(&token_of(&made))).await.status, 200);
        // A verification mail only with SMTP.
        let sent = m.sent().await;
        assert_eq!(sent.len(), usize::from(smtp), "{sent:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweeper_removes_expired_sessions_and_links() {
    use velvet_server::accounts::db::SessionKind;
    use velvet_server::accounts::scopes::Scopes;
    let m = mailing(false, false).await;
    let s = &m.server;
    let account = s.account(Uuid::new_v4()).await;
    let now = now_ms();
    let hour = 60 * 60 * 1000;
    let (dead, _) =
        s.db.create_session(
            account.id,
            SessionKind::Token,
            "t",
            Scopes::SYNC,
            Some(now + hour),
            now,
        )
        .await
        .unwrap();
    s.db.create_invite(None, now + hour, now).await.unwrap();
    s.db.create_email_token(account.id, EmailPurpose::Verify, now + hour, now)
        .await
        .unwrap();
    s.service.sweep().await;
    assert!(
        s.db.sessions(account.id)
            .await
            .unwrap()
            .iter()
            .any(|x| x.id == dead.id)
    );
    m.clock.advance(HOUR * 2);
    s.service.sweep().await;
    assert!(
        s.db.sessions(account.id)
            .await
            .unwrap()
            .iter()
            .all(|x| x.id != dead.id)
    );
    let again = s.db.delete_dead_rows(now + 3 * hour, 0).await.unwrap();
    assert_eq!(
        (again.sessions, again.invites, again.email_tokens),
        (0, 0, 0)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unconfirmed_accounts_expire_and_free_the_address() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let first = signup(s, "ana@example.com").await;
    assert_eq!(first.status, 201);
    let decoy = signup(s, "ana@example.com").await;
    assert_eq!(decoy.status, 201);
    // A confirmed account of the same age stays.
    assert_eq!(signup(s, "bo@example.com").await.status, 201);
    let link = m.token_mailed("bo@example.com", VERIFY_SUBJECT).await;
    assert_eq!(verify(s, &link).await.status, 204);

    // Not yet.
    m.clock.advance(DAY * 6);
    s.service.sweep().await;
    assert!(
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .is_some()
    );

    m.clock.advance(DAY * 2);
    s.service.sweep().await;
    assert!(
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        s.db.account_by_email("bo@example.com")
            .await
            .unwrap()
            .is_some()
    );
    for gone in [&first, &decoy] {
        let r = sync(s, &token_of(gone), client_of(gone)).await;
        assert_eq!((r.status, r.error()), (401, "signed_out"));
    }

    // The address is free: a real account again.
    let again = signup(s, "ana@example.com").await;
    assert_eq!(again.status, 201);
    let link = m.token_mailed("ana@example.com", VERIFY_SUBJECT).await;
    assert_eq!(verify(s, &link).await.status, 204);
    assert_eq!(
        sync(s, &token_of(&again), client_of(&again)).await.status,
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_a_reset_link_confirms_the_address() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let made = signup(s, "ana@example.com").await;
    assert_eq!(made.status, 201);
    let account =
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .unwrap();
    // An unverified address gets no reset mail; the operator's link is the
    // same kind of token.
    assert_eq!(reset_request(s, "ana@example.com").await.status, 202);
    let (_, link) =
        s.db.create_email_token(account.id, EmailPurpose::Reset, now_ms() + 60_000, now_ms())
            .await
            .unwrap();
    assert_eq!(reset_confirm(s, &link, NEW_PASSWORD).await.status, 204);
    let account = s.db.account_by_id(account.id).await.unwrap().unwrap();
    assert!(account.email_verified);
    let fresh = login(s, "ana@example.com", NEW_PASSWORD).await;
    assert_eq!(fresh.status, 200, "{}", fresh.body);
    assert_eq!(
        sync(s, &token_of(&fresh), client_of(&fresh)).await.status,
        200
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_smtp_sends_nothing_and_info_says_so() {
    let m = mailing(false, true).await;
    let s = &m.server;
    let info = get(s, "info", None).await;
    assert_eq!(info.status, 200);
    assert_eq!(info.body["smtp"], json!(false));
    assert_eq!(info.body["email_confirmation"], json!(false));
    assert_eq!(signup(s, "ana@example.com").await.status, 201);
    account(s, "bo@example.com", true).await;
    assert_eq!(reset_request(s, "bo@example.com").await.status, 202);
    assert!(m.sent().await.is_empty());

    let on = mailing(true, true).await;
    let info = get(&on.server, "info", None).await;
    assert_eq!(info.body["smtp"], json!(true));
    assert_eq!(info.body["email_confirmation"], json!(true));
    let off = mailing(true, false).await;
    let info = get(&off.server, "info", None).await;
    assert_eq!(info.body["smtp"], json!(true));
    assert_eq!(info.body["email_confirmation"], json!(false));
}

#[tokio::test(flavor = "multi_thread")]
async fn reset_request_is_202_for_unknown_unverified_and_verified() {
    let m = mailing(true, true).await;
    let s = &m.server;
    account(s, "unverified@example.com", false).await;
    account(s, "verified@example.com", true).await;
    for email in [
        "nobody@example.com",
        "unverified@example.com",
        " Verified@Example.com",
        "not an address",
    ] {
        let r = reset_request(s, email).await;
        assert_eq!(r.status, 202, "{email}: {}", r.body);
    }
    let sent = m.wait_for(1).await;
    let sent_later = m.sent().await;
    assert_eq!(sent_later.len(), 1, "{sent_later:?}");
    assert_eq!(sent[0].to, "verified@example.com");
    assert_eq!(sent[0].subject, RESET_SUBJECT);
    assert!(sent[0].body.contains(&format!("{WEB_URL}/#/reset?token=")));
    assert!(
        sent[0]
            .body
            .trim_end()
            .ends_with("If this wasn't you, ignore this email.")
    );

    // 3 per hour per address, silently.
    for _ in 0..3 {
        assert_eq!(reset_request(s, "verified@example.com").await.status, 202);
    }
    assert_eq!(m.sent().await.len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn reset_requests_are_limited_per_ip() {
    let m = mailing(true, true).await;
    let s = &m.server;
    for n in 0..30 {
        let r = reset_request(s, &format!("nobody{n}@example.com")).await;
        assert_eq!(r.status, 202, "{n}: {}", r.body);
    }
    let r = reset_request(s, "somebody@example.com").await;
    assert_eq!((r.status, r.error()), (429, "rate_limited"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_over_254_bytes_cannot_sign_up() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let address = |len: usize| format!("{}@example.com", "a".repeat(len - "@example.com".len()));
    let r = signup(s, &address(255)).await;
    assert_eq!((r.status, r.error()), (400, "email_invalid"));
    assert_eq!(reset_request(s, &address(300)).await.status, 202);
    assert!(m.sent().await.is_empty());
    assert_eq!(signup(s, &address(254)).await.status, 201);
}

/// Accounts made before the length limit keep working.
#[tokio::test(flavor = "multi_thread")]
async fn an_account_with_a_longer_address_still_signs_in_and_resets() {
    let dir = TempDir::new().unwrap();
    let m = mailing_with(Some(dir.path()), true, true).await;
    let s = &m.server;
    let id = account(s, "ana@example.com", true).await;
    let long = format!("{}@example.com", "a".repeat(300));
    rusqlite::Connection::open(dir.path().join(DB_FILE))
        .unwrap()
        .execute(
            "UPDATE accounts SET email = ?2 WHERE id = ?1",
            rusqlite::params![id, long],
        )
        .unwrap();

    assert_eq!(reset_request(s, &long).await.status, 202);
    let link = m.token_mailed(&long, RESET_SUBJECT).await;
    assert_eq!(reset_confirm(s, &link, NEW_PASSWORD).await.status, 204);
    assert_eq!(login(s, &long, NEW_PASSWORD).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_server_does_not_use_up_the_reset_link() {
    let s = TestServer::start(|c| c.limits.permit_wait = Duration::from_millis(200)).await;
    let id = account(&s, "ana@example.com", true).await;
    let (_, link) =
        s.db.create_email_token(id, EmailPurpose::Reset, now_ms() + 60_000, now_ms())
            .await
            .unwrap();
    s.service
        .hold_hash_permit(Duration::from_millis(1500))
        .await;
    let busy = reset_confirm(&s, &link, NEW_PASSWORD).await;
    assert_eq!((busy.status, busy.error()), (503, "busy"));

    tokio::time::sleep(Duration::from_millis(1800)).await;
    let retry = reset_confirm(&s, &link, NEW_PASSWORD).await;
    assert_eq!(retry.status, 204, "{}", retry.body);
    assert_eq!(login(&s, "ana@example.com", NEW_PASSWORD).await.status, 200);
}

/// An account with two sessions on a server whose database refuses to delete
/// sessions, as if the server stopped at that point. Returns a connection to
/// it (`DROP TRIGGER stop` lifts that), the account's id and the first
/// session's token.
async fn unable_to_sign_out(s: &TestServer, dir: &Path) -> (rusqlite::Connection, i64, String) {
    let token = token_of(&signup(s, "ana@example.com").await);
    assert_eq!(login(s, "ana@example.com", PASSWORD).await.status, 200);
    let account = s.db.account_by_email("ana@example.com").await;
    let con = rusqlite::Connection::open(dir.join(DB_FILE)).unwrap();
    con.execute_batch(
        "CREATE TRIGGER stop BEFORE DELETE ON sessions BEGIN SELECT RAISE(ABORT, 'stop'); END",
    )
    .unwrap();
    (con, account.unwrap().unwrap().id, token)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_that_cannot_sign_out_changes_nothing() {
    let dir = TempDir::new().unwrap();
    let m = mailing_with(Some(dir.path()), false, false).await;
    let s = &m.server;
    let (con, id, _) = unable_to_sign_out(s, dir.path()).await;
    let (_, link) =
        s.db.create_email_token(id, EmailPurpose::Reset, now_ms() + 60_000, now_ms())
            .await
            .unwrap();

    assert_eq!(reset_confirm(s, &link, NEW_PASSWORD).await.status, 500);
    let after = s.db.account_by_id(id).await.unwrap().unwrap();
    assert!(!after.email_verified);
    assert_eq!(login(s, "ana@example.com", PASSWORD).await.status, 200);

    // The link still works.
    con.execute_batch("DROP TRIGGER stop").unwrap();
    assert_eq!(reset_confirm(s, &link, NEW_PASSWORD).await.status, 204);
    assert!(s.db.sessions(id).await.unwrap().is_empty());
    assert_eq!(login(s, "ana@example.com", NEW_PASSWORD).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_change_that_cannot_sign_out_changes_nothing() {
    let dir = TempDir::new().unwrap();
    let m = mailing_with(Some(dir.path()), false, false).await;
    let s = &m.server;
    let (con, id, token) = unable_to_sign_out(s, dir.path()).await;
    let ids: Vec<i64> =
        s.db.sessions(id)
            .await
            .unwrap()
            .iter()
            .map(|s| s.id)
            .collect();
    let body = json!({ "password": PASSWORD, "new_password": NEW_PASSWORD, "revoke": ids });

    let r = post(s, "password", Some(&token), body.clone()).await;
    assert_eq!(r.status, 500, "{}", r.body);
    assert_eq!(login(s, "ana@example.com", PASSWORD).await.status, 200);

    con.execute_batch("DROP TRIGGER stop").unwrap();
    let r = post(s, "password", Some(&token), body).await;
    assert_eq!(r.status, 204, "{}", r.body);
    // The caller and the sign-in above, which wasn't listed.
    assert_eq!(s.db.sessions(id).await.unwrap().len(), 2);
    assert_eq!(login(s, "ana@example.com", NEW_PASSWORD).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn reset_link_works_once_and_revokes_sessions() {
    let m = mailing(true, false).await;
    let s = &m.server;
    let made = signup(s, "ana@example.com").await;
    let other = login(s, "ana@example.com", PASSWORD).await;
    assert_eq!(other.status, 200);
    let account =
        s.db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .unwrap();
    s.db.set_verified(account.id, true).await.unwrap();

    assert_eq!(reset_request(s, "ana@example.com").await.status, 202);
    let link = m.token_mailed("ana@example.com", RESET_SUBJECT).await;
    // A password the rules refuse doesn't use the link up.
    let short = reset_confirm(s, &link, "short").await;
    assert_eq!((short.status, short.error()), (400, "password_too_short"));
    assert_eq!(reset_confirm(s, &link, NEW_PASSWORD).await.status, 204);
    let again = reset_confirm(s, &link, "another password").await;
    assert_eq!((again.status, again.error()), (400, "token_invalid"));
    let wrong_kind = verify(s, &link).await;
    assert_eq!(wrong_kind.error(), "token_invalid");

    for token in [token_of(&made), token_of(&other)] {
        let me = get(s, "me", Some(&token)).await;
        assert_eq!((me.status, me.error()), (401, "signed_out"));
    }
    assert_eq!(login(s, "ana@example.com", PASSWORD).await.status, 401);
    assert_eq!(login(s, "ana@example.com", NEW_PASSWORD).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_uses_up_the_accounts_other_links() {
    let m = mailing(true, true).await;
    let s = &m.server;
    let account = account(s, "ana@example.com", false).await;
    let link = |purpose| async move {
        s.db.create_email_token(account, purpose, now_ms() + 60_000, now_ms())
            .await
            .unwrap()
            .1
    };
    let used = link(EmailPurpose::Reset).await;
    let second_reset = link(EmailPurpose::Reset).await;
    let verify_link = link(EmailPurpose::Verify).await;
    assert_eq!(reset_confirm(s, &used, NEW_PASSWORD).await.status, 204);

    let again = reset_confirm(s, &second_reset, "another password").await;
    assert_eq!((again.status, again.error()), (400, "token_invalid"));
    assert_eq!(verify(s, &verify_link).await.error(), "token_invalid");
    assert_eq!(login(s, "ana@example.com", NEW_PASSWORD).await.status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn reset_link_expires_after_an_hour() {
    let m = mailing(true, true).await;
    let s = &m.server;
    account(s, "ana@example.com", true).await;

    assert_eq!(reset_request(s, "ana@example.com").await.status, 202);
    let early = m.token_mailed("ana@example.com", RESET_SUBJECT).await;
    m.clock.advance(HOUR + Duration::from_secs(1));
    let late = reset_confirm(s, &early, NEW_PASSWORD).await;
    assert_eq!((late.status, late.error()), (400, "token_invalid"));

    assert_eq!(reset_request(s, "ana@example.com").await.status, 202);
    m.wait_for(2).await;
    let link = m.token_mailed("ana@example.com", RESET_SUBJECT).await;
    assert_ne!(link, early);
    m.clock.advance(Duration::from_secs(59 * 60));
    assert_eq!(reset_confirm(s, &link, NEW_PASSWORD).await.status, 204);
}

/// Runs the binary with `vars` (and none of the email settings otherwise):
/// whether it exited, and its output.
fn run_binary(vars: &[(&str, &str)]) -> (Option<std::process::ExitStatus>, String) {
    let dir = tempfile::TempDir::new().unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_velvet-server"));
    for k in ["WEB_URL", "SMTP_URL", "SMTP_FROM"] {
        cmd.env_remove(k);
    }
    cmd.env("DATA_DIR", dir.path())
        .env("LISTEN", "127.0.0.1:0")
        .envs(vars.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (status, text)
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_web_url_or_half_smtp_config_fails_start() {
    // The binary, from the environment.
    for (vars, named) in [
        (&[][..], "WEB_URL"),
        (&[("WEB_URL", "ftp://web.example")][..], "WEB_URL"),
        (&[("WEB_URL", "https://")][..], "WEB_URL"),
        (
            &[
                ("WEB_URL", "https://web.example"),
                ("SMTP_URL", "smtp://localhost:2525"),
            ][..],
            "SMTP_FROM",
        ),
        (
            &[
                ("WEB_URL", "https://web.example"),
                ("SMTP_FROM", "velvet@example.com"),
            ][..],
            "SMTP_URL",
        ),
    ] {
        let (status, out) = run_binary(vars);
        let status = status.unwrap_or_else(|| panic!("{vars:?}: still running\n{out}"));
        assert!(!status.success(), "{vars:?}");
        assert!(out.contains(named), "{vars:?}: {out}");
    }

    // And a Config built in code.
    let dir = tempfile::TempDir::new().unwrap();
    let base = || {
        let mut cfg = Config::new(dir.path().to_path_buf());
        cfg.web_url = "https://web.example/".into();
        cfg
    };
    let err = |cfg: Config| VelvetServer::new(cfg).err().expect("a start-up error");
    let mut cfg = base();
    cfg.web_url = String::new();
    assert!(err(cfg).contains("WEB_URL"));
    let mut cfg = base();
    cfg.smtp_url = Some("smtp://localhost:2525".into());
    assert!(err(cfg).contains("SMTP_FROM"));
    let mut cfg = base();
    cfg.smtp_from = Some("velvet@example.com".into());
    assert!(err(cfg).contains("SMTP_URL"));
    let mut cfg = base();
    cfg.smtp_url = Some("smtp://localhost:2525".into());
    cfg.smtp_from = Some("not an address".into());
    assert!(err(cfg).contains("SMTP_FROM"));
    assert!(VelvetServer::new(base()).is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweeper_keeps_unconfirmed_accounts_that_have_tasks() {
    let dir = tempfile::TempDir::new().unwrap();
    // Before confirmation is turned on: one account syncs, one never does.
    let before = mailing_with(Some(dir.path()), true, false).await;
    let synced = signup(&before.server, "ana@example.com").await;
    assert_eq!(signup(&before.server, "bo@example.com").await.status, 201);
    let (token, client) = (token_of(&synced), client_of(&synced));
    assert_eq!(sync(&before.server, &token, client).await.status, 200);

    // Then the operator turns it on.
    let after = mailing_with(Some(dir.path()), true, true).await;
    after.clock.advance(DAY * 8);
    after.server.service.sweep().await;
    let db = &after.server.db;
    assert!(
        db.account_by_email("bo@example.com")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        db.account_by_email("ana@example.com")
            .await
            .unwrap()
            .is_some()
    );
    // Its version is still there (read through the first server, which
    // doesn't require confirmation).
    let child = reqwest::Client::new()
        .get(format!(
            "{}/v1/client/get-child-version/{}",
            before.server.s(&token),
            Uuid::nil()
        ))
        .header("X-Client-Id", client.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(child.status(), 200);
}
