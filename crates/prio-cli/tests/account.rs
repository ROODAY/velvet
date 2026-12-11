//! `prio login`, session sync and `prio logout`, against a prio-server of
//! each test's own (`target/debug/prio-server`; skipped locally when it's
//! missing: `cargo build -p prio-server`). Every prompt answer is fed on
//! stdin; every run is checked for printed secrets ([`common::run_env`]).

mod common;

use common::*;
use prio_core::account::{AccountApi, ReqwestHttp, TokenExpiry};
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::key::{EncryptionKey, KeyFormat, parse_key};
use prio_core::sync::{KeyCheck, SyncConfig, check_key};
use prio_core::test_support::{Account, PrioServer, spawn_prio_server};
use prio_core::{ListKey, NewTask, TaskStatus};
use std::path::Path;

const SAVE_THESE: &str =
    "Save these in your password manager. Without them, nobody can recover your tasks.";
const WRONG_KEY: &str = "This key doesn't unlock this account's tasks.";

fn api(a: &Account) -> AccountApi<ReqwestHttp> {
    AccountApi::new(a.server.clone(), ReqwestHttp::new().unwrap())
}

fn new_account(srv: &PrioServer) -> Account {
    block_on(Account::new(srv))
}

fn engine() -> Engine {
    block_on(Engine::open_in_memory(EngineConfig { tz: chrono_tz::UTC })).unwrap()
}

fn add(e: &Engine, title: &str) {
    block_on(e.exec(Command::AddTask(NewTask {
        list: ListKey::MyTasks,
        parent: None,
        title: title.into(),
        details: String::new(),
        when: None,
        deadline: None,
        starred: false,
        repeat: None,
    })))
    .unwrap();
}

fn titles(e: &Engine) -> Vec<String> {
    let mut t: Vec<String> = e
        .snapshot()
        .tasks
        .values()
        .filter(|t| t.status != TaskStatus::Deleted)
        .map(|t| t.title.clone())
        .collect();
    t.sort();
    t
}

/// The titles `prio show --json` lists as open.
fn cli_titles(data: &Path) -> Vec<String> {
    let v = json(data, &["show"]);
    let mut t: Vec<String> = v["open"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["task"]["title"].as_str().unwrap().to_string())
        .collect();
    t.sort();
    t
}

/// The 24-word line in `out`.
fn words_in(out: &str) -> String {
    let lines: Vec<&str> = out
        .lines()
        .filter(|l| l.split_whitespace().count() == 24)
        .collect();
    assert_eq!(lines.len(), 1, "one line of 24 words in:\n{out}");
    lines[0].trim().to_string()
}

#[test]
fn login_new_account_generates_and_shows_words_once() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    // A fresh device on an empty data dir, a new empty account: an empty
    // answer to the key prompt generates the key.
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let out = login_ok(a, &srv.url, &acct.email, &[""], &[]);
    assert!(out.stdout.contains(SAVE_THESE), "{}", out.all());
    let words = words_in(&out.stdout);
    assert_eq!(out.all().matches(&words).count(), 1, "{}", out.all());
    assert!(
        out.stdout.contains(&format!(
            "Signed in as {} on {}.",
            acct.email,
            host(&srv.url)
        )),
        "{}",
        out.all()
    );
    let key = parse_key(&words).unwrap().key;
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key"))
            .unwrap()
            .trim(),
        key.to_raw()
    );
    assert!(a.join("session.token").exists());
    let account: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(a.join("account.json")).unwrap()).unwrap();
    assert_eq!(account["server"], srv.url);
    assert_eq!(account["email"], acct.email);
    assert_eq!(account["client_id"], acct.client_id.to_string());
    assert_eq!(account["key_format"], 2);
    assert_eq!(saved_server(a), srv.url);
    assert_eq!(ok(a, &["server"]).trim(), srv.url);

    ok(a, &["add", "from a"]);
    let synced = ok(a, &["sync"]);
    assert!(synced.contains("synced"), "{synced}");
    assert!(!synced.contains(&words));

    // The words unlock the account; another device signs in with them.
    let cfg = SyncConfig::session(
        &acct.server,
        &acct.session,
        acct.client_id,
        &key,
        KeyFormat::Raw,
        false,
    );
    assert_eq!(block_on(check_key(&cfg)).unwrap(), KeyCheck::Unlocks);
    let b = tempfile::tempdir().unwrap();
    let out = login_ok(b.path(), &srv.url, &acct.email, &[&words], &[]);
    assert!(!out.all().contains(&words) && !out.stdout.contains(SAVE_THESE));
    assert_eq!(cli_titles(b.path()), ["from a"]);
}

#[test]
fn login_with_a_wrong_key_saves_nothing() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let e = engine();
    add(&e, "secret task");
    block_on(e.sync(acct.config(false))).unwrap();
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let wrong = EncryptionKey::generate().to_words();
    let out = login(a, &srv.url, &acct.email, &[&wrong], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains(WRONG_KEY), "{}", out.all());
    assert!(!out.all().contains(&wrong));
    for f in ["session.token", "encryption.key", "account.json"] {
        assert!(!a.join(f).exists(), "{f}");
    }
    // The end of input at the key prompt is an error, not an empty answer.
    let out = login(a, &srv.url, &acct.email, &[], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("stdin ended"), "{}", out.all());
    assert!(!out.stdout.contains(SAVE_THESE));
    // An empty answer on an account with data is an error, not a new key.
    let out = login(a, &srv.url, &acct.email, &[""], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(!out.stdout.contains(SAVE_THESE));
    assert!(!a.join("session.token").exists());
}

#[test]
fn login_with_a_matching_legacy_key_keeps_the_replica() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    // A migrated account: format 1, the device's old prio1 client id.
    let acct = block_on(Account::legacy(&srv));
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    ok(a, &["add", "synced before"]);
    ok(a, &["key-set", &acct.legacy_key().encode()]);
    let legacy = run(a, &["sync"], "");
    assert_eq!(legacy.code, 0, "{}", legacy.all());
    assert!(
        legacy
            .stderr
            .contains("This device isn't signed in; it syncs with a bare key. Run `prio login`."),
        "{}",
        legacy.all()
    );
    assert!(a.join("last_client_id").exists());
    // Another device of the account, synced before the migration: a rebuild
    // or upload would give it a history that isn't its own.
    let e = engine();
    block_on(e.sync(acct.config(false))).unwrap();
    assert_eq!(titles(&e), ["synced before"]);
    ok(a, &["add", "offline edit"]);

    // Only the password is asked: the stored key's client id matches.
    let out = login_ok(a, &srv.url, &acct.email, &[], &[]);
    assert!(!out.stderr.contains("Encryption key"), "{}", out.all());
    assert!(!a.join("sync.key").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key"))
            .unwrap()
            .trim(),
        acct.key.to_raw()
    );
    // The same replica kept syncing: no upload, and the other device's
    // plain sync (no HistoryMismatch) gets the unsynced edit.
    assert!(!a.join("upload-pending.json").exists());
    block_on(e.sync(acct.config(false))).unwrap();
    assert_eq!(titles(&e), ["offline edit", "synced before"]);
    let again = ok(a, &["sync"]);
    assert!(again.contains("synced (no changes)"), "{again}");
}

#[test]
fn login_after_rotation_rejoins_and_reports() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let ea = engine();
    add(&ea, "shared");
    add(&ea, "other");
    block_on(ea.sync(acct.config(false))).unwrap();
    // B signs in with the words and pulls.
    let b = tempfile::tempdir().unwrap();
    let b = b.path();
    login_ok(b, &srv.url, &acct.email, &[&acct.key.to_words()], &[]);
    assert_eq!(cli_titles(b), ["other", "shared"]);
    // B, offline: an edit that never synced.
    let v = json(b, &["show"]);
    let id = v["open"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["task"]["title"] == "shared")
        .unwrap()["task"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(b, &["edit", &id, "--title", "from B"]);

    // A replaces the key: uploads to the pending id, then commits.
    let pending = block_on(api(&acct).rotate_begin(&acct.session, &acct.password)).unwrap();
    let new_key = EncryptionKey::generate();
    let up = SyncConfig::session(
        &acct.server,
        &acct.session,
        pending,
        &new_key,
        KeyFormat::Raw,
        false,
    );
    block_on(ea.upload_to_server(up)).unwrap();
    let (client_id, format) =
        block_on(api(&acct).rotate_commit(&acct.session, &acct.password)).unwrap();
    let rotated = Account {
        client_id,
        key: new_key.clone(),
        format,
        ..acct.clone()
    };

    // B was signed out; it signs in with the new words and rejoins.
    let err = fail(b, &["sync"]);
    assert!(err.contains("Signed out."), "{err}");
    let out = login_ok(b, &srv.url, &acct.email, &[&new_key.to_words()], &[]);
    assert!(
        out.stdout
            .contains("1 change from this device was added after the key change."),
        "{}",
        out.all()
    );
    assert_eq!(cli_titles(b), ["from B", "other"]);
    block_on(ea.sync(rotated.config(false))).unwrap();
    assert_eq!(titles(&ea), ["from B", "other"]);
}

#[test]
fn login_unconfirmed_wording_follows_info() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    // Confirmation is off on the test server (no SMTP): the server's own
    // wrong-credentials text. The confirmation wording is unit-tested in
    // `account_cmd`.
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let out = run(
        a.path(),
        &["login", "--server", &srv.url, "--email", &acct.email],
        "not the password\n",
    );
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("The email address or password is wrong."),
        "{}",
        out.all()
    );
    assert!(!out.stderr.contains("confirm your email"), "{}", out.all());
    assert!(!a.path().join("session.token").exists());
}

/// The id of the CLI's session ("cli test"), seen from `acct`'s.
fn cli_session_id(acct: &Account) -> i64 {
    block_on(api(acct).sessions(&acct.session))
        .unwrap()
        .into_iter()
        .find(|s| s.name == "cli test")
        .expect("the CLI's session")
        .id
}

#[test]
fn sync_after_remote_sign_out_says_signed_out() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &srv.url, &acct.email, &[""], &[]);
    ok(a, &["add", "kept"]);
    block_on(api(&acct).revoke(&acct.session, cli_session_id(&acct))).unwrap();
    let token = std::fs::read_to_string(a.join("session.token")).unwrap();
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("Signed out. Sign in again to keep syncing. Run `prio login`."),
        "{}",
        out.all()
    );
    assert!(!out.all().contains(token.trim()));
    assert!(!a.join("session.token").exists());
    assert!(a.join("encryption.key").exists());
    assert_eq!(cli_titles(a), ["kept"]);
    // Signing back in needs only the password.
    let back = login_ok(a, &srv.url, &acct.email, &[], &[]);
    assert!(!back.stderr.contains("Encryption key"), "{}", back.all());
    ok(a, &["sync"]);
}

#[test]
fn logout_keeps_data_and_remove_data_removes_it() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &srv.url, &acct.email, &[""], &[]);
    ok(a, &["add", "kept"]);
    ok(a, &["sync"]);
    let id = cli_session_id(&acct);
    let out = ok(a, &["logout"]);
    assert!(out.contains("Signed out"), "{out}");
    assert!(!a.join("session.token").exists());
    assert!(a.join("encryption.key").exists() && a.join("account.json").exists());
    assert_eq!(cli_titles(a), ["kept"]);
    let sessions = block_on(api(&acct).sessions(&acct.session)).unwrap();
    assert!(sessions.iter().all(|s| s.id != id), "revoked on the server");
    // Logging out again is fine; there's nothing to revoke.
    ok(a, &["logout"]);

    // Back in with the password only, then out with the data.
    login_ok(a, &srv.url, &acct.email, &[], &[]);
    let err = fail(a, &["logout", "--remove-data"]);
    assert!(err.contains("--yes"), "{err}");
    assert!(a.join("session.token").exists() && a.join("encryption.key").exists());
    let out = ok(a, &["logout", "--remove-data", "--yes"]);
    for f in [
        "session.token",
        "encryption.key",
        "account.json",
        "last_client_id",
        "server.url",
        "taskchampion.sqlite3",
    ] {
        assert!(!a.join(f).exists(), "{f} still there");
        assert!(out.contains(f), "{f} not reported: {out}");
    }
    assert!(cli_titles(a).is_empty());
}

#[test]
fn server_change_while_signed_in_points_to_login() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &srv.url, &acct.email, &[""], &[]);
    assert_eq!(ok(a, &["server"]).trim(), srv.url);
    let err = fail(a, &["server", "http://127.0.0.1:1/sync"]);
    assert!(
        err.contains(&format!(
            "You're signed in to {}. To use another server, run `prio login --server <url>` (add `--upload` to upload this device's tasks to an empty account).",
            host(&srv.url)
        )),
        "{err}"
    );
    assert_eq!(saved_server(a), srv.url);
    // A bare key doesn't override the session.
    let key = block_on(Account::legacy(&srv)).legacy_key().encode();
    let out = run_env(a, &["sync"], "", &[("PRIO_SYNC_KEY", &key)]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("This device is signed in"),
        "{}",
        out.all()
    );
}

#[test]
fn sync_of_a_disabled_account_says_so() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    // Unverified too (no email on the test server): that isn't the reason.
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &srv.url, &acct.email, &[""], &[]);
    srv.admin(&["disable", &acct.email]);
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("This account is disabled. Ask the server's operator."),
        "{}",
        out.all()
    );
    assert!(!out.stderr.contains("Confirm your email"), "{}", out.all());
}

#[test]
fn prio_token_env_syncs_without_files() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let e = engine();
    add(&e, "for the agent");
    block_on(e.sync(acct.config(false))).unwrap();
    let token = |scopes: &[&str]| {
        let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
        block_on(api(&acct).create_token(&acct.session, "agent", &scopes, TokenExpiry::Never))
            .unwrap()
            .token
            .as_str()
            .to_string()
    };
    let full = token(&["sync", "account:read"]);
    let words = acct.key.to_words();
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let env = [
        ("PRIO_TOKEN", full.as_str()),
        ("PRIO_KEY", words.as_str()),
        ("PRIO_SERVER", srv.url.as_str()),
    ];
    let out = run_env(a, &["sync"], "", &env);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!out.all().contains(&words));
    assert_eq!(cli_titles(a), ["for the agent"]);
    for f in ["session.token", "encryption.key", "account.json"] {
        assert!(!a.join(f).exists(), "{f}");
    }

    // A sync-only token needs the account named.
    let sync_only = token(&["sync"]);
    let b = tempfile::tempdir().unwrap();
    let env = [
        ("PRIO_TOKEN", sync_only.as_str()),
        ("PRIO_KEY", words.as_str()),
        ("PRIO_SERVER", srv.url.as_str()),
    ];
    let out = run_env(b.path(), &["sync"], "", &env);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains(
            "set PRIO_CLIENT_ID and PRIO_KEY_FORMAT, or give the token the account:read scope"
        ),
        "{}",
        out.all()
    );
    let id = acct.client_id.to_string();
    let mut env = env.to_vec();
    env.push(("PRIO_CLIENT_ID", id.as_str()));
    env.push(("PRIO_KEY_FORMAT", "2"));
    let out = run_env(b.path(), &["sync"], "", &env);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(cli_titles(b.path()), ["for the agent"]);
}

#[test]
fn sync_history_mismatch_offers_rejoin() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    // The same account (client id and key) on two servers.
    let acct = block_on(Account::legacy(&s1));
    let moved = block_on(acct.legacy_on(&s2));
    let words = acct.key.to_words();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    ok(a, &["add", "from a"]);
    login_ok(a, &s1.url, &acct.email, &[&words], &[]);
    login_ok(b, &s1.url, &acct.email, &[&words], &[]);
    // A moves to the second server with a new history.
    login_ok(a, &s2.url, &moved.email, &[], &["--upload"]);
    ok(a, &["add", "later on a"]);
    ok(a, &["sync"]);
    // B, offline, then signed in on the second server (its files pointed
    // there, as after a move): its history isn't the server's.
    ok(b, &["add", "offline on b"]);
    let there = block_on(moved.device());
    std::fs::write(b.join("session.token"), there.session.as_str()).unwrap();
    std::fs::write(b.join("server.url"), format!("{}\n\n", s2.url)).unwrap();
    let account = serde_json::json!({
        "server": s2.url,
        "email": moved.email,
        "client_id": moved.client_id,
        "key_format": 1,
    });
    std::fs::write(b.join("account.json"), account.to_string()).unwrap();
    let err = fail(b, &["sync"]);
    assert!(
        err.contains("This server's tasks don't match this device's. Run `prio sync --rejoin` (keeps this device's changes) or `prio sync --keep-server`."),
        "{err}"
    );
    let out = ok(b, &["sync", "--rejoin"]);
    assert!(
        out.contains("1 change from this device was added after the key change."),
        "{out}"
    );
    assert_eq!(cli_titles(b), ["from a", "later on a", "offline on b"]);
    ok(b, &["sync"]);
    ok(a, &["sync"]);
    assert_eq!(cli_titles(a), ["from a", "later on a", "offline on b"]);
}

#[test]
fn no_secret_in_any_output() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    // Every run in these tests is checked by `run_env` for the dir's token
    // and raw key. This one walks the commands once more, also checking for
    // the other session's token and the key in every form.
    let acct = new_account(&srv);
    let e = engine();
    add(&e, "task");
    block_on(e.sync(acct.config(false))).unwrap();
    let forms = [
        acct.key.to_words(),
        acct.key.to_raw(),
        acct.session.as_str().to_string(),
    ];
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let mut outs = vec![
        login(
            a,
            &srv.url,
            &acct.email,
            &[&EncryptionKey::generate().to_words()],
            &[],
        ),
        login(a, &srv.url, &acct.email, &[&acct.key.to_raw()], &[]),
    ];
    for args in [
        &["sync"][..],
        &["--json", "sync"],
        &["key-info"],
        &["--json", "key-info"],
        &["server"],
        &["server", "http://127.0.0.1:1/sync"],
    ] {
        outs.push(run(a, args, ""));
    }
    block_on(api(&acct).revoke(&acct.session, cli_session_id(&acct))).unwrap();
    outs.push(run(a, &["sync"], ""));
    outs.push(run(a, &["logout"], ""));
    for o in &outs {
        for s in &forms {
            assert!(!o.all().contains(s.as_str()), "a secret in:\n{}", o.all());
        }
    }
    let info = &outs[4];
    assert!(
        info.stdout
            .contains(&format!("client id: {}", acct.client_id)),
        "{}",
        info.all()
    );
}

#[test]
fn key_stdin_without_a_terminal_reads_the_password_first() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let acct = new_account(&srv);
    let e = engine();
    add(&e, "piped");
    block_on(e.sync(acct.config(false))).unwrap();
    let words = acct.key.to_words();
    let password = prio_core::test_support::TEST_PASSWORD;
    let args = |extra: &'static str| {
        let mut v = vec![
            "login".to_string(),
            "--server".into(),
            srv.url.clone(),
            "--email".into(),
            acct.email.clone(),
            "--key-stdin".into(),
        ];
        if !extra.is_empty() {
            v.push(extra.into());
        }
        v
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let argv = args("");
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    // The key first is the wrong order: it is never sent as the password
    // (the key line is taken as the password and is wrong).
    let Some(out) = run_without_tty(a, &argv, &format!("{words}\n{password}\n")) else {
        return;
    };
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    assert!(!a.join("session.token").exists());
    // The documented order: the password line, then the key.
    let out = run_without_tty(a, &argv, &format!("{password}\n{words}\n")).unwrap();
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    for s in [words.as_str(), password] {
        assert!(!out.stdout.contains(s) && !out.stderr.contains(s));
    }
    assert_eq!(cli_titles(a), ["piped"]);
    // --key-stdin needs --email.
    let out = run(
        a,
        &["login", "--server", &srv.url, "--key-stdin"],
        &format!("{password}\n{words}\n"),
    );
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("--key-stdin needs --email"),
        "{}",
        out.all()
    );
}

#[test]
fn legacy_device_after_a_rotation_is_offered_rejoin() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    // A legacy device (bare prio1 key, plain route) that hasn't signed in.
    let acct = block_on(Account::legacy(&srv));
    let l = tempfile::tempdir().unwrap();
    let l = l.path();
    ok(l, &["add", "shared"]);
    ok(l, &["add", "other"]);
    ok(l, &["key-set", &acct.legacy_key().encode()]);
    ok(l, &["sync"]);
    let ea = engine();
    block_on(ea.sync(acct.config(false))).unwrap();
    // L, offline: an edit that never synced.
    let v = json(l, &["show"]);
    let id = v["open"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["task"]["title"] == "shared")
        .unwrap()["task"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    ok(l, &["edit", &id, "--title", "from L"]);

    // Another device replaces the key.
    let pending = block_on(api(&acct).rotate_begin(&acct.session, &acct.password)).unwrap();
    let new_key = EncryptionKey::generate();
    let up = SyncConfig::session(
        &acct.server,
        &acct.session,
        pending,
        &new_key,
        KeyFormat::Raw,
        false,
    );
    block_on(ea.upload_to_server(up)).unwrap();
    let (client_id, format) =
        block_on(api(&acct).rotate_commit(&acct.session, &acct.password)).unwrap();
    let rotated = Account {
        client_id,
        key: new_key.clone(),
        format,
        ..acct.clone()
    };

    // L signs in with the new words: asked, with --rejoin recommended.
    let new_words = new_key.to_words();
    let out = login(l, &srv.url, &acct.email, &[&new_words], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains(
            "--rejoin (same tasks under a new key: keeps this device's changes) (recommended)"
        ),
        "{}",
        out.all()
    );
    let out = login_ok(l, &srv.url, &acct.email, &[&new_words], &["--rejoin"]);
    assert!(
        out.stdout
            .contains("1 change from this device was added after the key change."),
        "{}",
        out.all()
    );
    assert_eq!(cli_titles(l), ["from L", "other"]);
    block_on(ea.sync(rotated.config(false))).unwrap();
    assert_eq!(titles(&ea), ["from L", "other"]);
}
