//! `velvet login`, session sync and `velvet logout`, against a velvet-server of
//! each test's own (`target/debug/velvet-server`; skipped locally when it's
//! missing: `cargo build -p velvet-server`). Every prompt answer is fed on
//! stdin; every run is checked for printed secrets ([`common::run_env`]).

mod common;

use common::*;
use std::path::Path;
use velvet_core::account::{AccountApi, ReqwestHttp, TokenExpiry};
use velvet_core::engine::{Command, Engine, EngineConfig};
use velvet_core::key::{EncryptionKey, KeyFormat, parse_key};
use velvet_core::sync::{KeyCheck, SyncConfig, check_key};
use velvet_core::test_support::{
    Account, VelvetServer, spawn_velvet_server, spawn_velvet_server_with_accounts_of,
};
use velvet_core::{ListKey, NewTask, TaskStatus};

const SAVE_THESE: &str =
    "Save these in your password manager. Without them, nobody can recover your tasks.";
const WRONG_KEY: &str = "This key doesn't unlock this account's tasks.";

fn api(a: &Account) -> AccountApi<ReqwestHttp> {
    AccountApi::new(a.server.clone(), ReqwestHttp::new().unwrap())
}

fn new_account(srv: &VelvetServer) -> Account {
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
        nag: None,
        priority: None,
        tags: vec![],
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

/// The titles `velvet show --json` lists as open.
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
    let Some(srv) = spawn_velvet_server() else {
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
    let Some(srv) = spawn_velvet_server() else {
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

/// A server restored to before the key was replaced: the password is enough,
/// also for the next device.
#[test]
fn login_puts_the_account_back_after_a_restore() {
    let Some(mut srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "before"]);
    ok(a, &["sync"]);
    // The backup, which has the accounts and tasks as of now.
    let mut restored = spawn_velvet_server_with_accounts_of(&srv).unwrap();
    restored.restore(&srv.backup());
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    let words = words_in(&out.stdout);
    ok(a, &["add", "after"]);
    ok(a, &["sync"]);
    let b = tempfile::tempdir().unwrap();
    let b = b.path();
    login_ok(b, &srv.url, &acct.email, &[&words], &[]);
    ok(b, &["add", "offline on b"]);
    for data in [a, b] {
        for file in std::fs::read_dir(data).unwrap() {
            let file = file.unwrap().path();
            if let Ok(text) = std::fs::read_to_string(&file) {
                std::fs::write(file, text.replace(&srv.url, &restored.url)).unwrap();
            }
        }
    }

    let err = fail(a, &["sync"]);
    let why = "Your server was restored to before you changed your key.";
    assert!(err.contains(why) && err.contains("`velvet login`"), "{err}");
    let key = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    let out = login_ok(a, &restored.url, &acct.email, &[], &[]);
    assert!(out.stderr.contains(&format!("{why} Your tasks are back.")));
    // The other one finds it done, with the key it has.
    let out = login_ok(b, &restored.url, &acct.email, &[], &[]);
    assert!(!out.all().contains(why), "{}", out.all());
    ok(a, &["sync"]);
    for data in [a, b] {
        assert_eq!(cli_titles(data), ["after", "before", "offline on b"]);
        let has = std::fs::read_to_string(data.join("encryption.key")).unwrap();
        assert_eq!(has.trim(), key.trim());
    }
}

#[test]
fn login_after_rotation_rejoins_and_reports() {
    let Some(srv) = spawn_velvet_server() else {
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

/// The same account again, and still empty: this device's tasks fill it. As it
/// has another uid, the device asks first (answered by the flag).
#[test]
fn login_to_an_empty_recreated_account_uploads() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (b, acct, _) = cli_device(&srv);
    let b = b.path();
    ok(b, &["add", "mine"]);
    ok(b, &["sync"]);
    ok(b, &["add", "offline"]);
    block_on(api(&acct).delete_account(&acct.session, &acct.password)).unwrap();
    let signed = block_on(api(&acct).signup(&acct.email, &acct.password, "x", None)).unwrap();
    let out = login_ok(b, &srv.url, &acct.email, &[""], &["--add-local-tasks"]);
    let again = Account {
        session: signed.session,
        client_id: signed.client_id,
        format: signed.key_format,
        ..acct
    };
    let key = parse_key(&words_in(&out.stdout)).unwrap().key;
    assert_eq!(server_titles(&again, &key), ["mine", "offline"]);
}

/// An account deleted and created again under the same email has another
/// client id, like a rotation, but other tasks: login must not rejoin it
/// (that would mix the two) and asks instead.
#[test]
fn login_to_a_recreated_account_asks_instead_of_rejoining() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (b, acct, _) = cli_device(&srv);
    let b = b.path();
    ok(b, &["add", "mine"]);
    ok(b, &["sync"]);
    ok(b, &["add", "offline"]);
    let before = account_json(b);
    let token = std::fs::read_to_string(b.join("session.token")).unwrap();

    // The account is deleted, and created again with the same email and
    // another key; a device puts a task in it.
    block_on(api(&acct).delete_account(&acct.session, &acct.password)).unwrap();
    let signed = block_on(api(&acct).signup(&acct.email, &acct.password, "x", None)).unwrap();
    assert_ne!(signed.client_id, acct.client_id);
    let again = Account {
        session: signed.session,
        client_id: signed.client_id,
        key: EncryptionKey::generate(),
        format: signed.key_format,
        ..acct.clone()
    };
    let other = engine();
    add(&other, "new account's");
    block_on(other.sync(again.config(false))).unwrap();

    let words = again.key.to_words();
    for extra in [
        &["--add-local-tasks"][..],
        &["--add-local-tasks", "--rejoin"][..],
    ] {
        let out = login(b, &srv.url, &acct.email, &[&words], extra);
        assert_eq!(out.code, 1, "{extra:?}: {}", out.all());
        let err = &out.stderr;
        assert!(
            err.contains("holds other tasks")
                && err.contains("--merge")
                && err.contains("--keep-server")
                && !err.contains("(recommended)")
                && !err.contains("added after the key change"),
            "{extra:?}: {}",
            out.all()
        );
        // Nothing changed here, and nothing reached the account.
        assert_eq!(cli_titles(b), ["mine", "offline"], "{extra:?}");
        assert_eq!(account_json(b), before, "{extra:?}");
        assert_eq!(
            std::fs::read_to_string(b.join("session.token")).unwrap(),
            token,
            "{extra:?}"
        );
        let check = engine();
        block_on(check.sync(again.config(false))).unwrap();
        assert_eq!(titles(&check), ["new account's"], "{extra:?}");
    }
    // The choices it names work: merge keeps both.
    login_ok(
        b,
        &srv.url,
        &acct.email,
        &[&words],
        &["--merge", "--add-local-tasks"],
    );
    assert_eq!(cli_titles(b), ["mine", "new account's", "offline"]);
}

/// A pending key settles on sign-in by the account's client id. Signing in
/// to another account keeps another account's pending key (set aside: it
/// may be the only copy of its new key); for the same account it's dropped.
#[test]
fn login_keeps_another_accounts_pending_key() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    let pending_file = |key: &EncryptionKey| {
        remember_secret(&key.to_raw());
        serde_json::json!({
            "client_id": uuid::Uuid::new_v4(),
            "old_client_id": uuid::Uuid::new_v4(),
            "key": key.to_raw(),
        })
        .to_string()
    };
    // Same account: neither id is the account's now, so it's dropped.
    std::fs::write(
        a.join("encryption.key.pending"),
        pending_file(&EncryptionKey::generate()),
    )
    .unwrap();
    login_ok(a, &srv.url, &acct.email, &[], &[]);
    assert!(!a.join("encryption.key.pending").exists());
    assert!(!a.join("encryption.key.pending.damaged").exists());

    // Another account: kept aside, unchanged.
    let text = pending_file(&EncryptionKey::generate());
    std::fs::write(a.join("encryption.key.pending"), &text).unwrap();
    let other = new_account(&srv);
    let out = login_ok(a, &srv.url, &other.email, &[""], &["--keep-server"]);
    assert!(
        out.stderr.contains("encryption.key.pending.damaged"),
        "{}",
        out.all()
    );
    assert!(!a.join("encryption.key.pending").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key.pending.damaged")).unwrap(),
        text
    );
    assert_eq!(account_json(a)["email"], other.email);
}

/// A pairing code pasted at the key prompt points to `velvet join`, and the
/// code (it holds a key) is never echoed.
#[test]
fn pairing_code_at_the_key_prompt_points_to_join() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let raw = EncryptionKey::generate().to_raw();
    remember_secret(&raw);
    let code = format!("VELVETTASKS://pair?server=https%3A%2F%2Fa.example&grant=g123&key={raw}");
    let out = login(a, &srv.url, &acct.email, &[&code], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("this is a pairing code")
            && out.stderr.contains("Run `velvet join <code>` instead."),
        "{}",
        out.all()
    );
    assert!(out.stderr.contains("invalid key:"), "{}", out.all());
    assert!(!out.stderr.contains("invalid input:"), "{}", out.all());
    assert!(!out.all().contains("g123"), "{}", out.all());
    assert!(!a.join("account.json").exists());
}

#[test]
fn login_unconfirmed_wording_follows_info() {
    let Some(srv) = spawn_velvet_server() else {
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
    let Some(srv) = spawn_velvet_server() else {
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
            .contains("Signed out. Sign in again to keep syncing. Run `velvet login`."),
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
    let Some(srv) = spawn_velvet_server() else {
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
    // Leftovers of the engine and the CLI go too; anything else stays, and
    // nothing below the data dir is touched.
    let tmp = format!(".session.token.{}.tmp", uuid::Uuid::new_v4());
    let leftovers = [
        "taskchampion.prio-wipe-pending",
        "upload-pending.json.tmp",
        "encryption.key.pending.damaged",
        "encryption.key.pending.damaged.2",
        &tmp,
    ];
    let other_tmp = format!(".notes.{}.tmp", uuid::Uuid::new_v4());
    let unrelated = [
        "notes.txt",
        "encryption.key.pending.damagedx",
        ".session.token.tmp",
        &other_tmp,
    ];
    for f in leftovers.iter().chain(&unrelated) {
        std::fs::write(a.join(f), "x").unwrap();
    }
    std::fs::create_dir(a.join("sub")).unwrap();
    std::fs::write(a.join("sub").join("encryption.key.pending.damaged"), "x").unwrap();
    let out = ok(a, &["logout", "--remove-data", "--yes"]);
    for f in [
        "session.token",
        "encryption.key",
        "account.json",
        "last_client_id",
        "last_account.json",
        "server.url",
        "taskchampion.sqlite3",
    ]
    .iter()
    .chain(&leftovers)
    {
        assert!(!a.join(f).exists(), "{f} still there");
        assert!(out.contains(*f), "{f} not reported: {out}");
    }
    for f in &unrelated {
        assert!(a.join(f).exists(), "{f} removed");
    }
    assert!(
        a.join("sub")
            .join("encryption.key.pending.damaged")
            .exists()
    );
    assert!(cli_titles(a).is_empty());
}

#[test]
fn server_change_while_signed_in_points_to_login() {
    let Some(srv) = spawn_velvet_server() else {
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
            "You're signed in to {}. To use another server, run `velvet login --server <url>` (add `--upload` to upload this device's tasks to an empty account).",
            host(&srv.url)
        )),
        "{err}"
    );
    assert_eq!(saved_server(a), srv.url);
}

#[test]
fn sync_of_a_disabled_account_says_so() {
    let Some(srv) = spawn_velvet_server() else {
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
fn velvet_token_env_syncs_without_files() {
    let Some(srv) = spawn_velvet_server() else {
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
        ("VELVET_TOKEN", full.as_str()),
        ("VELVET_KEY", words.as_str()),
        ("VELVET_SERVER", srv.url.as_str()),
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
        ("VELVET_TOKEN", sync_only.as_str()),
        ("VELVET_KEY", words.as_str()),
        ("VELVET_SERVER", srv.url.as_str()),
    ];
    let out = run_env(b.path(), &["sync"], "", &env);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("set VELVET_CLIENT_ID, or give the token the account:read scope"),
        "{}",
        out.all()
    );
    let id = acct.client_id.to_string();
    let mut env = env.to_vec();
    env.push(("VELVET_CLIENT_ID", id.as_str()));
    env.push(("VELVET_KEY_FORMAT", "2"));
    let out = run_env(b.path(), &["sync"], "", &env);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(cli_titles(b.path()), ["for the agent"]);
}

/// An agent token without `account:read`, the account's key and the
/// environment for `velvet sync`, without `VELVET_KEY_FORMAT`.
fn sync_only_env(srv: &VelvetServer) -> (Account, String, String) {
    let acct = new_account(srv);
    let e = engine();
    add(&e, "for the agent");
    block_on(e.sync(acct.config(false))).unwrap();
    let scopes = vec!["sync".to_string()];
    let token =
        block_on(api(&acct).create_token(&acct.session, "agent", &scopes, TokenExpiry::Never))
            .unwrap()
            .token
            .as_str()
            .to_string();
    let words = acct.key.to_words();
    (acct, token, words)
}

#[test]
fn key_format_env_defaults_to_2() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (acct, token, words) = sync_only_env(&srv);
    let id = acct.client_id.to_string();
    let a = tempfile::tempdir().unwrap();
    let env = [
        ("VELVET_TOKEN", token.as_str()),
        ("VELVET_KEY", words.as_str()),
        ("VELVET_SERVER", srv.url.as_str()),
        ("VELVET_CLIENT_ID", id.as_str()),
    ];
    let out = run_env(a.path(), &["sync"], "", &env);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(cli_titles(a.path()), ["for the agent"]);
}

#[test]
fn key_format_env_1_is_refused() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (acct, token, words) = sync_only_env(&srv);
    let id = acct.client_id.to_string();
    let a = tempfile::tempdir().unwrap();
    for (format, msg) in [
        (
            "1",
            "VELVET_KEY_FORMAT 1 is no longer supported (Velvet 0.5); use 2 or leave it unset",
        ),
        ("3", "VELVET_KEY_FORMAT must be 2"),
    ] {
        let env = [
            ("VELVET_TOKEN", token.as_str()),
            ("VELVET_KEY", words.as_str()),
            ("VELVET_SERVER", srv.url.as_str()),
            ("VELVET_CLIENT_ID", id.as_str()),
            ("VELVET_KEY_FORMAT", format),
        ];
        let out = run_env(a.path(), &["sync"], "", &env);
        assert_eq!(out.code, 1, "{format}: {}", out.all());
        assert!(out.stderr.contains(msg), "{format}: {}", out.all());
        assert!(cli_titles(a.path()).is_empty(), "{format}");
    }
}

#[test]
fn sync_puts_two_histories_of_the_account_together() {
    let Some(s1) = spawn_velvet_server() else {
        return;
    };
    // The account, and a second server holding it without its data (a
    // server it moves to).
    let acct = block_on(Account::new(&s1));
    let s2 = spawn_velvet_server_with_accounts_of(&s1).expect("velvet-server starts");
    let moved = acct.moved_to(&s2);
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
    // there, as after a move): its history isn't the server's, and nothing
    // is asked.
    ok(b, &["add", "offline on b"]);
    let there = block_on(moved.device());
    std::fs::write(b.join("session.token"), there.session.as_str()).unwrap();
    std::fs::write(b.join("server.url"), format!("{}\n\n", s2.url)).unwrap();
    let account = serde_json::json!({
        "server": s2.url,
        "email": moved.email,
        "client_id": moved.client_id,
        "key_format": moved.format as u8,
    });
    std::fs::write(b.join("account.json"), account.to_string()).unwrap();
    ok(b, &["sync"]);
    assert_eq!(cli_titles(b), ["from a", "later on a", "offline on b"]);
    ok(b, &["sync"]);
    ok(a, &["sync"]);
    assert_eq!(cli_titles(a), ["from a", "later on a", "offline on b"]);
}

#[test]
fn sync_puts_back_what_a_restored_server_lost() {
    let Some(mut srv) = spawn_velvet_server() else {
        return;
    };
    let acct = block_on(Account::new(&srv));
    let words = acct.key.to_words();
    let empty = srv.backup();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    ok(a, &["add", "one"]);
    ok(a, &["add", "two"]);
    login_ok(a, &srv.url, &acct.email, &[&words], &[]);
    login_ok(b, &srv.url, &acct.email, &[&words], &[]);
    let backup = srv.backup();
    ok(a, &["add", "after the backup"]);
    ok(a, &["sync"]);
    ok(b, &["add", "offline on b"]);

    // Restored: no question and no new sign-in.
    srv.restore(&backup);
    let out = ok(a, &["sync"]);
    assert!(
        out.contains("The server was missing 1 change. This device put it back."),
        "{out}"
    );
    assert!(!ok(a, &["sync"]).contains("missing"));
    ok(b, &["sync"]);
    ok(a, &["sync"]);
    let all = ["after the backup", "offline on b", "one", "two"];
    assert_eq!(cli_titles(a), all);
    assert_eq!(cli_titles(b), all);

    // The account's tasks are gone, and the device has to sign in again: that
    // puts everything back, without `--upload`.
    ok(a, &["logout"]);
    srv.restore(&empty);
    let out = login_ok(a, &srv.url, &acct.email, &[&words], &[]).all();
    assert!(out.contains("This device put them back."), "{out}");
    ok(b, &["sync"]);
    assert_eq!(cli_titles(a), all);
    assert_eq!(cli_titles(b), all);
    let c = tempfile::tempdir().unwrap();
    login_ok(c.path(), &srv.url, &acct.email, &[&words], &[]);
    assert_eq!(cli_titles(c.path()), all);
}

#[test]
fn no_secret_in_any_output() {
    let Some(srv) = spawn_velvet_server() else {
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
        &["account"],
        &["--json", "account"],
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
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let acct = new_account(&srv);
    let e = engine();
    add(&e, "piped");
    block_on(e.sync(acct.config(false))).unwrap();
    let words = acct.key.to_words();
    let password = velvet_core::test_support::TEST_PASSWORD;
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

/// A data dir that synced this server and account but has no
/// `account.json` (one from before accounts, or with it lost): after
/// another device replaced the key, the sign-in recommends `--rejoin`.
#[test]
fn device_without_account_file_after_a_rotation_is_offered_rejoin() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let acct = new_account(&srv);
    let l = tempfile::tempdir().unwrap();
    let l = l.path();
    ok(l, &["add", "shared"]);
    ok(l, &["add", "other"]);
    login_ok(l, &srv.url, &acct.email, &[&acct.key.to_words()], &[]);
    ok(l, &["logout"]);
    std::fs::remove_file(l.join("account.json")).unwrap();
    assert!(l.join("last_client_id").exists() && l.join("server.url").exists());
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

// ---- Task 9: pairing, account, devices, tokens, password, Taskwarrior,
// key show and rotate, delete.

const STRONG: &str = "vX9#qL2!mZ7$wR4@tK8%";
const PAIR_WARNING: &str = "Anyone with this code can sign in as you and read your tasks for the next 10 minutes. Don't share it or screenshot it.";
const NOT_SIGNED_IN: &str = "Not signed in. Run `velvet login`.";

/// A CLI device signed in to a new account whose key it generated: the dir,
/// the account (its own session is another device) and the words.
fn cli_device(srv: &VelvetServer) -> (tempfile::TempDir, Account, String) {
    let acct = new_account(srv);
    let d = tempfile::tempdir().unwrap();
    let out = login_ok(d.path(), &srv.url, &acct.email, &[""], &[]);
    let words = words_in(&out.stdout);
    (d, acct, words)
}

fn password_line() -> String {
    format!("{}\n", velvet_core::test_support::TEST_PASSWORD)
}

fn raw_of(words: &str) -> String {
    parse_key(words).unwrap().key.to_raw()
}

fn account_json(data: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(data.join("account.json")).unwrap()).unwrap()
}

/// The id of the session that `a`'s own token is.
fn own_session_id(a: &Account) -> i64 {
    block_on(api(a).sessions(&a.session))
        .unwrap()
        .into_iter()
        .find(|s| s.current)
        .unwrap()
        .id
}

fn signed_out(a: &Account) -> bool {
    matches!(
        block_on(api(a).me(&a.session)),
        Err(velvet_core::VelvetError::SignedOut)
    )
}

#[test]
fn pair_code_sets_up_a_second_cli_device() {
    use velvet_core::pairing::PairCode;
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, words) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "from a"]);
    ok(a, &["sync"]);
    let raw = raw_of(&words);
    let out = run_allowing(a, &["pair"], "", &[], &[&raw]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.all().contains(PAIR_WARNING), "{}", out.all());
    let code = out
        .stdout
        .lines()
        .find(|l| l.starts_with("velvettasks://pair?"))
        .expect("the code")
        .trim()
        .to_string();
    assert_eq!(out.all().matches(&code).count(), 1, "shown once");
    let PairCode::Pair { server, grant, key } = PairCode::parse(&code).unwrap();
    assert_eq!(server.as_str(), srv.url);
    assert_eq!(key.to_raw(), raw);
    assert_eq!(out.all().matches(&grant).count(), 1);
    remember_secret(&grant);

    // B redeems it: no password, no key typed.
    let b = tempfile::tempdir().unwrap();
    let b = b.path();
    let out = run(
        b,
        &["join", "--device-name", "paired"],
        &format!("{code}\n"),
    );
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stdout.contains(&format!(
            "Signed in as {} on {}.",
            acct.email,
            host(&srv.url)
        )),
        "{}",
        out.all()
    );
    assert!(!out.all().contains(&code) && !out.all().contains(&words));
    assert_eq!(cli_titles(b), ["from a"]);
    assert_eq!(account_json(b)["email"], acct.email);
    let names: Vec<String> = block_on(api(&acct).sessions(&acct.session))
        .unwrap()
        .into_iter()
        .map(|s| s.name)
        .collect();
    assert!(names.contains(&"paired".to_string()), "{names:?}");
    ok(b, &["add", "from b"]);
    ok(b, &["sync"]);
    ok(a, &["sync"]);
    assert_eq!(cli_titles(a), ["from a", "from b"]);

    // The code works once.
    let c = tempfile::tempdir().unwrap();
    let c = c.path();
    let err = fail_in(c, &["join"], &format!("{code}\n"));
    assert!(err.contains("pairing code"), "{err}");
    assert!(!c.join("session.token").exists());
    // A key isn't a pairing code.
    let err = fail_in(c, &["join"], &format!("{words}\n"));
    assert!(
        err.contains(
            "Use `velvet login` with a key, or paste a pairing code from another device's Settings."
        ),
        "{err}"
    );
    assert!(!err.contains(&words));
}

#[test]
fn account_shows_no_key() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, words) = cli_device(&srv);
    let a = a.path();
    let out = ok(a, &["account"]);
    for want in [
        format!("server: {}", srv.url),
        format!("email: {}", acct.email),
        "verified: no".to_string(),
        format!("client id: {}", acct.client_id),
        "key format: 2".to_string(),
    ] {
        assert!(out.contains(&want), "{want} in:\n{out}");
    }
    assert!(!out.contains(&words));
    let v = json(a, &["account"]);
    assert_eq!(v["email"], acct.email);
    assert_eq!(v["server"], srv.url);
    assert_eq!(v["client_id"], acct.client_id.to_string());
    assert_eq!(v["key_format"], 2);
    assert_eq!(v["email_verified"], false);
    assert!(!v.to_string().contains(&words));
    // Every account command needs a session.
    let empty = tempfile::tempdir().unwrap();
    for args in [
        &["account"][..],
        &["devices"],
        &["pair"],
        &["password"],
        &["token", "create", "x"],
        &["taskwarrior", "--yes"],
        &["account", "delete", "--yes"],
        &["key", "rotate", "--yes"],
    ] {
        let err = fail(empty.path(), args);
        assert!(err.contains(NOT_SIGNED_IN), "{args:?}: {err}");
    }
}

#[test]
fn password_change_revokes_others_and_keeps_listed() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    let keep = block_on(acct.device());
    let gone = block_on(acct.device());
    let keep_id = own_session_id(&keep).to_string();
    remember_secret(STRONG);
    // New passwords that don't match change nothing.
    let out = run(
        a,
        &["password"],
        &format!("{}{STRONG}\n{STRONG}x\n", password_line()),
    );
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("don't match"), "{}", out.all());
    assert!(!signed_out(&gone));

    let out = run(
        a,
        &["password", "--keep", &keep_id],
        &format!("{}{STRONG}\n{STRONG}\n", password_line()),
    );
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stdout
            .contains("Signed out 2 other devices and tokens."),
        "{}",
        out.all()
    );
    assert!(!signed_out(&keep));
    assert!(signed_out(&gone) && signed_out(&acct));
    let http = api(&acct);
    assert!(block_on(http.login(&acct.email, STRONG, "x")).is_ok());
    assert!(block_on(http.login(&acct.email, &acct.password, "x")).is_err());
    ok(a, &["sync"]);
}

#[test]
fn weak_password_needs_confirmation() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    let weak = "password1";
    let out = run(
        a,
        &["password"],
        &format!("{}{weak}\n{weak}\nn\n", password_line()),
    );
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("Use it anyway?"), "{}", out.all());
    assert!(
        out.stderr.contains("Password not changed."),
        "{}",
        out.all()
    );
    // Nothing changed: the old password works, the other session is alive.
    let http = api(&acct);
    assert!(block_on(http.login(&acct.email, &acct.password, "x")).is_ok());
    assert!(!signed_out(&acct));
    let out = run(
        a,
        &["password"],
        &format!("{}{weak}\n{weak}\ny\n", password_line()),
    );
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(block_on(http.login(&acct.email, weak, "x")).is_ok());
}

#[test]
fn devices_list_and_revoke() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    let out = ok(a, &["devices"]);
    let mine = out
        .lines()
        .find(|l| l.contains("cli test"))
        .expect("this device");
    assert!(mine.starts_with('*'), "{out}");
    let other = out
        .lines()
        .find(|l| l.contains("test device"))
        .expect("the other device");
    assert!(!other.starts_with('*'), "{out}");
    let v = json(a, &["devices"]);
    let all = v.as_array().unwrap();
    assert_eq!(all.len(), 2, "{v}");
    let other_id = all.iter().find(|s| s["name"] == "test device").unwrap()["id"]
        .as_i64()
        .unwrap();
    assert!(
        all.iter()
            .any(|s| s["name"] == "cli test" && s["current"] == true)
    );
    let out = ok(a, &["devices", "revoke", &other_id.to_string()]);
    assert!(out.contains("Revoked"), "{out}");
    assert!(signed_out(&acct));
    assert_eq!(json(a, &["devices"]).as_array().unwrap().len(), 1);
    // Revoking this device's own session signs it out here too.
    let own = all.iter().find(|s| s["current"] == true).unwrap()["id"]
        .as_i64()
        .unwrap();
    let out = ok(a, &["devices", "revoke", &own.to_string()]);
    assert!(out.contains("signed out"), "{out}");
    assert!(!a.join("session.token").exists());
    assert!(a.join("encryption.key").exists());
    let err = fail(a, &["devices"]);
    assert!(err.contains(NOT_SIGNED_IN), "{err}");
}

#[test]
fn token_create_prints_once_and_syncs_with_velvet_token() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, words) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "for the agent"]);
    ok(a, &["sync"]);
    let out = run(a, &["token", "create", "agent"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    let token = out.stdout.lines().next().unwrap().trim().to_string();
    assert_eq!(token.len(), 43, "{}", out.all());
    assert_eq!(out.all().matches(&token).count(), 1);
    remember_secret(&token);
    assert!(!out.all().contains(&words) && !out.all().contains(&raw_of(&words)));
    let line = out
        .stdout
        .lines()
        .find(|l| l.starts_with("VELVET_SERVER="))
        .expect("the settings line");
    let vars: Vec<(&str, &str)> = line
        .split_whitespace()
        .map(|kv| kv.split_once('=').unwrap())
        .collect();
    let id = acct.client_id.to_string();
    assert_eq!(
        vars,
        [
            ("VELVET_SERVER", srv.url.as_str()),
            ("VELVET_CLIENT_ID", id.as_str()),
            ("VELVET_KEY_FORMAT", "2")
        ]
    );
    // A sync-only token syncs a fresh dir with those settings and the key.
    let b = tempfile::tempdir().unwrap();
    let mut env = vars.clone();
    env.push(("VELVET_TOKEN", &token));
    env.push(("VELVET_KEY", &words));
    let out = run_env(b.path(), &["sync"], "", &env);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(cli_titles(b.path()), ["for the agent"]);
    let listed = json(a, &["devices"]);
    let entry = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "agent")
        .unwrap()
        .clone();
    assert_eq!(entry["kind"], "token");
    assert_eq!(entry["scopes"], serde_json::json!(["sync"]));

    // `pair` is as strong as a device: said first.
    let out = run(
        a,
        &[
            "token",
            "create",
            "pairer",
            "--scope",
            "pair",
            "--expires",
            "30",
        ],
        "",
    );
    assert_eq!(out.code, 0, "{}", out.all());
    remember_secret(out.stdout.lines().next().unwrap());
    assert!(
        out.all()
            .contains("A token with `pair` can set up devices, which is as strong as a device."),
        "{}",
        out.all()
    );

    // Removed: the token is signed out.
    let tid = entry["id"].as_i64().unwrap().to_string();
    let out = ok(a, &["token", "rm", &tid]);
    assert!(out.contains("Removed"), "{out}");
    let out = run_env(b.path(), &["sync"], "", &env);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("Signed out."), "{}", out.all());
}

#[test]
fn token_name_is_validated() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, _, _) = cli_device(&srv);
    let a = a.path();
    let long = "x".repeat(101);
    for bad in ["", "   ", long.as_str()] {
        let err = fail(a, &["token", "create", bad]);
        assert!(err.contains("1 to 100 characters"), "{err}");
    }
    let err = fail(a, &["token", "create", "n", "--scope", "nope"]);
    assert!(err.contains("unknown scope"), "{err}");
    let err = fail(a, &["token", "create", "n", "--expires", "45"]);
    assert!(err.contains("30, 90 or a date"), "{err}");
    let err = fail(a, &["token", "create", "n", "--expires", "2001-01-01"]);
    assert!(err.contains("can't be before today"), "{err}");
    assert_eq!(json(a, &["devices"]).as_array().unwrap().len(), 2);
    // 100 characters after trimming is fine.
    let name = format!("  {}  ", "y".repeat(100));
    let out = run(a, &["token", "create", &name], "");
    assert_eq!(out.code, 0, "{}", out.all());
    remember_secret(out.stdout.lines().next().unwrap());
}

#[test]
fn key_show_needs_the_flag() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, _, words) = cli_device(&srv);
    let a = a.path();
    let err = fail(a, &["key", "show"]);
    assert!(err.contains("--yes-show-key"), "{err}");
    assert!(!err.contains(&words));
    let out = run_allowing(a, &["key", "show", "--yes-show-key"], "", &[], &[&words]);
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(out.stdout.trim(), words);
    let raw = raw_of(&words);
    let out = run_allowing(
        a,
        &["key", "show", "--yes-show-key", "--raw"],
        "",
        &[],
        &[&raw],
    );
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(out.stdout.trim(), raw);
}

#[test]
fn key_rotate_end_to_end() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, words) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "shared"]);
    ok(a, &["add", "other"]);
    ok(a, &["sync"]);
    // B, signed in with the words, then offline with an edit.
    let b = tempfile::tempdir().unwrap();
    let b = b.path();
    login_ok(b, &srv.url, &acct.email, &[&words], &[]);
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

    // Without --yes off a terminal: nothing happens.
    let err = fail_in(a, &["key", "rotate"], &password_line());
    assert!(err.contains("--yes"), "{err}");

    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.all().contains("future data only"), "{}", out.all());
    assert!(out.stdout.contains(SAVE_THESE), "{}", out.all());
    let new_words = words_in(&out.stdout);
    assert_ne!(new_words, words);
    remember_secret(&new_words);
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key"))
            .unwrap()
            .trim(),
        raw_of(&new_words)
    );
    let account = account_json(a);
    assert_ne!(account["client_id"], acct.client_id.to_string());
    assert_eq!(account["key_format"], 2);
    assert_eq!(
        std::fs::read_to_string(a.join("last_client_id"))
            .unwrap()
            .trim(),
        account["client_id"].as_str().unwrap()
    );
    assert_eq!(cli_titles(a), ["other", "shared"]);
    let synced = ok(a, &["sync"]);
    assert!(synced.contains("synced"), "{synced}");
    // The old words don't unlock the account any more.
    let c = tempfile::tempdir().unwrap();
    let out = login(c.path(), &srv.url, &acct.email, &[&words], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains(WRONG_KEY), "{}", out.all());

    // B: signed out; signs in with the new words, keeping its edit.
    let err = fail(b, &["sync"]);
    assert!(err.contains("Signed out."), "{err}");
    let out = login_ok(b, &srv.url, &acct.email, &[&new_words], &[]);
    assert!(
        out.stderr
            .contains("This account now uses a different encryption key."),
        "{}",
        out.all()
    );
    assert!(
        out.stdout
            .contains("1 change from this device was added after the key change."),
        "{}",
        out.all()
    );
    assert_eq!(cli_titles(b), ["from B", "other"]);
    ok(a, &["sync"]);
    assert_eq!(cli_titles(a), ["from B", "other"]);
}

/// With `VELVET_KEY` set, the old key would override the new one after a
/// rotation: refused before anything happens.
#[test]
fn key_rotate_refuses_while_velvet_key_is_set() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, words) = cli_device(&srv);
    let a = a.path();
    let key = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    let out = run_env(
        a,
        &["key", "rotate", "--yes"],
        &password_line(),
        &[("VELVET_KEY", &raw_of(&words))],
    );
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("Unset VELVET_KEY first: after the rotation it would override the new key."),
        "{}",
        out.all()
    );
    assert!(!a.join("encryption.key.pending").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key")).unwrap(),
        key
    );
    assert_eq!(account_json(a)["client_id"], acct.client_id.to_string());
    let me = block_on(api(&acct).me(&acct.session)).unwrap();
    assert_eq!(me.client_id, acct.client_id);
}

#[test]
fn key_rotate_abort() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "x"]);
    // Another device began a rotation: this one's writes wait.
    block_on(api(&acct).rotate_begin(&acct.session, &acct.password)).unwrap();
    let err = fail(a, &["sync"]);
    assert!(
        err.contains("Sync paused: your encryption key is being replaced."),
        "{err}"
    );
    let out = run(a, &["key", "rotate", "--abort"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stdout
            .contains("No key rotation is pending now: the old key stays in use."),
        "{}",
        out.all()
    );
    ok(a, &["sync"]);
    // Nothing pending: aborting again is fine. A wrong password isn't.
    let out = run(a, &["key", "rotate", "--abort"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    let out = run(a, &["key", "rotate", "--abort"], "not it\n");
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("The password is wrong."),
        "{}",
        out.all()
    );
}

/// A rotation another device began and never finished is dropped (and
/// said so) before this one starts. A wrong password begins nothing.
#[test]
fn key_rotate_drops_a_rotation_left_pending() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "x"]);
    ok(a, &["sync"]);
    let out = run(a, &["key", "rotate", "--yes"], "not it\n");
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("The password is wrong."),
        "{}",
        out.all()
    );
    assert!(!out.stderr.contains("wasn't replaced"), "{}", out.all());
    assert!(
        !out.stderr.contains("Another key replacement"),
        "{}",
        out.all()
    );

    block_on(api(&acct).rotate_begin(&acct.session, &acct.password)).unwrap();
    ok(a, &["add", "y"]);
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stderr.contains(
            "Another key replacement was pending (started on this device or another, and never finished): dropping it first."
        ),
        "{}",
        out.all()
    );
    assert!(
        out.stdout.contains("Replaced the encryption key."),
        "{}",
        out.all()
    );
    let mut t = cli_titles(a);
    t.sort();
    assert_eq!(t, ["x", "y"]);
}

/// A damaged `encryption.key.pending` is reported on sync (which carries on
/// with the saved key), blocks `key rotate`, and `--abort` sets it aside
/// without deleting it.
#[test]
fn a_damaged_pending_key_file_is_reported_and_set_aside() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, _acct, _) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "x"]);
    let junk = "{ not a key";
    std::fs::write(a.join("encryption.key.pending"), junk).unwrap();
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stderr.contains("the pending key file is damaged"),
        "{}",
        out.all()
    );
    assert!(!out.stderr.contains(junk), "{}", out.all());
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("the pending key file is damaged"),
        "{}",
        out.all()
    );
    let out = run(a, &["key", "rotate", "--abort"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stdout.contains("encryption.key.pending.damaged"),
        "{}",
        out.all()
    );
    assert!(!a.join("encryption.key.pending").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key.pending.damaged")).unwrap(),
        junk
    );
    // Quiet again, and a second damaged file doesn't overwrite the first.
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!out.stderr.contains("damaged"), "{}", out.all());
    std::fs::write(a.join("encryption.key.pending"), "second").unwrap();
    let out = run(a, &["key", "rotate", "--abort"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key.pending.damaged")).unwrap(),
        junk
    );
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key.pending.damaged.2")).unwrap(),
        "second"
    );
}

/// A damaged pending file whose rotation actually went through: `--abort`
/// says so and keeps the file for the new key.
#[test]
fn abort_with_a_damaged_file_after_a_committed_rotation_says_so() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    // This device's own session commits (as an interrupted `velvet key rotate`
    // would have), so it stays signed in.
    let own = velvet_core::sync::Session::new(
        std::fs::read_to_string(a.join("session.token"))
            .unwrap()
            .trim()
            .to_string(),
    )
    .unwrap();
    let ea = engine();
    let pending = block_on(api(&acct).rotate_begin(&own, &acct.password)).unwrap();
    let up = SyncConfig::session(
        &acct.server,
        &own,
        pending,
        &EncryptionKey::generate(),
        KeyFormat::Raw,
        false,
    );
    block_on(ea.upload_to_server(up)).unwrap();
    block_on(api(&acct).rotate_commit(&own, &acct.password)).unwrap();
    std::fs::write(a.join("encryption.key.pending"), "{ damaged").unwrap();
    let out = run(a, &["key", "rotate", "--abort"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stdout.contains("The key rotation went through"),
        "{}",
        out.all()
    );
    assert!(out.stdout.contains("velvet login"), "{}", out.all());
    assert!(a.join("encryption.key.pending.damaged").exists());
}

#[test]
fn key_rotate_failure_before_commit_keeps_the_old_key() {
    use velvet_core::test_support::{Fault, fault_proxy};
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let proxy = fault_proxy(&srv.url);
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let out = login_ok(a, &proxy.url, &acct.email, &[""], &[]);
    let words = words_in(&out.stdout);
    ok(a, &["add", "kept"]);
    ok(a, &["sync"]);
    let key_before = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    let account_before = account_json(a);

    // The commit is refused: after the begin and the upload.
    proxy.fail("rotate/commit", Fault::Refuse);
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("The key wasn't replaced"),
        "{}",
        out.all()
    );
    // The words were shown before the commit; they aren't used.
    assert!(out.stdout.contains(SAVE_THESE), "{}", out.all());
    assert!(out.stderr.contains("aren't used"), "{}", out.all());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key")).unwrap(),
        key_before
    );
    assert_eq!(account_json(a), account_before);
    assert!(!a.join("encryption.key.pending").exists());
    proxy.heal();
    // The pending rotation was dropped: writes under the old key go through.
    ok(a, &["add", "after"]);
    ok(a, &["sync"]);
    let old = Account {
        key: parse_key(&words).unwrap().key,
        ..acct.clone()
    };
    let e = engine();
    block_on(e.sync(old.config(false))).unwrap();
    assert_eq!(titles(&e), ["after", "kept"]);

    // The commit's reply is lost, but it went through: the new key is saved.
    proxy.fail("rotate/commit", Fault::LoseReply);
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    let new_words = words_in(&out.stdout);
    remember_secret(&new_words);
    proxy.heal();
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key"))
            .unwrap()
            .trim(),
        raw_of(&new_words)
    );
    ok(a, &["sync"]);
    assert_eq!(cli_titles(a), ["after", "kept"]);
}

#[test]
fn account_delete_keeps_local_tasks() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, _) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "mine"]);
    ok(a, &["sync"]);
    // Off a terminal without --yes: nothing is deleted.
    let out = run(a, &["account", "delete"], &password_line());
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("Export your tasks first: `velvet export > tasks.json`."),
        "{}",
        out.all()
    );
    assert!(a.join("session.token").exists());
    assert!(!signed_out(&acct));

    let out = run(a, &["account", "delete", "--yes"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!a.join("session.token").exists() && !a.join("account.json").exists());
    assert!(a.join("encryption.key").exists());
    assert_eq!(cli_titles(a), ["mine"]);
    assert!(signed_out(&acct));
    assert!(block_on(api(&acct).login(&acct.email, &acct.password, "x")).is_err());
}

/// An agent token with `scopes` (plus `sync`), made through the API.
fn agent_token(acct: &Account, scopes: &[&str]) -> String {
    let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
    let t = block_on(api(acct).create_token(&acct.session, "agent", &scopes, TokenExpiry::Never))
        .unwrap()
        .token
        .as_str()
        .to_string();
    remember_secret(&t);
    t
}

#[test]
fn token_commands_without_account_read_change_nothing() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let acct = new_account(&srv);
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    // `token rm` can't tell a token from a device without account:read: it
    // refuses rather than revoke what may be a device.
    let other = block_on(acct.device());
    let other_id = own_session_id(&other).to_string();
    let dw = agent_token(&acct, &["devices:write"]);
    let env = [
        ("VELVET_TOKEN", dw.as_str()),
        ("VELVET_SERVER", srv.url.as_str()),
    ];
    let out = run_env(d, &["token", "rm", &other_id], "", &env);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("couldn't check"), "{}", out.all());
    assert!(!signed_out(&other));
}

#[test]
fn key_rotate_with_an_unknown_outcome_is_settled_later() {
    use velvet_core::test_support::{Fault, fault_proxy};
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let proxy = fault_proxy(&srv.url);
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let out = login_ok(a, &proxy.url, &acct.email, &[""], &[]);
    let words = words_in(&out.stdout);
    ok(a, &["add", "kept"]);
    ok(a, &["sync"]);
    let key_before = std::fs::read_to_string(a.join("encryption.key")).unwrap();

    // The commit goes through, but its reply is lost and so is the `me`
    // asked after it (the first `me`, before the rotation, passes).
    proxy.fail("rotate/commit", Fault::LoseReply);
    proxy.fail_after("account/api/me", Fault::Refuse, 1);
    let out = run(a, &["--json", "key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("Couldn't tell"), "{}", out.all());
    // With --json the words were shown before the commit, on stderr.
    assert!(out.stderr.contains(SAVE_THESE), "{}", out.all());
    let new_words = words_in(&out.stderr);
    remember_secret(&new_words);
    assert!(a.join("encryption.key.pending").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key")).unwrap(),
        key_before
    );
    proxy.heal();

    // The next sync learns that it went through, adopts the key and rejoins.
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(out.stderr.contains("went through"), "{}", out.all());
    assert!(!a.join("encryption.key.pending").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key"))
            .unwrap()
            .trim(),
        raw_of(&new_words)
    );
    assert_ne!(account_json(a)["client_id"], acct.client_id.to_string());
    ok(a, &["add", "after"]);
    ok(a, &["sync"]);
    // Another device signs in with the new words and gets everything.
    let b = tempfile::tempdir().unwrap();
    login_ok(b.path(), &srv.url, &acct.email, &[&new_words], &[]);
    assert_eq!(cli_titles(b.path()), ["after", "kept"]);
    assert!(!words.is_empty());
}

#[test]
fn key_rotate_unknown_outcome_that_did_not_commit_is_dropped() {
    use velvet_core::test_support::{Fault, fault_proxy};
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let proxy = fault_proxy(&srv.url);
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &proxy.url, &acct.email, &[""], &[]);
    ok(a, &["add", "kept"]);
    ok(a, &["sync"]);
    let key_before = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    let id_before = account_json(a)["client_id"].clone();
    // The commit never reaches the server, and the `me` after it fails.
    proxy.fail("rotate/commit", Fault::Refuse);
    proxy.fail_after("account/api/me", Fault::Refuse, 1);
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 1, "{}", out.all());
    remember_secret(&words_in(&out.stdout));
    assert!(a.join("encryption.key.pending").exists());
    proxy.heal();
    // `key rotate` settles it first: not committed, so the key is dropped.
    // The rotation is still pending on the server; a new one replaces it.
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!a.join("encryption.key.pending").exists());
    let new_words = words_in(&out.stdout);
    remember_secret(&new_words);
    assert_ne!(
        std::fs::read_to_string(a.join("encryption.key")).unwrap(),
        key_before
    );
    assert_ne!(account_json(a)["client_id"], id_before);
    ok(a, &["add", "after"]);
    ok(a, &["sync"]);
    let b = tempfile::tempdir().unwrap();
    login_ok(b.path(), &srv.url, &acct.email, &[&new_words], &[]);
    assert_eq!(cli_titles(b.path()), ["after", "kept"]);
}

#[test]
fn a_pending_key_with_the_old_id_waits_for_an_abort() {
    use velvet_core::test_support::{Fault, fault_proxy};
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let proxy = fault_proxy(&srv.url);
    let acct = new_account(&srv);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &proxy.url, &acct.email, &[""], &[]);
    ok(a, &["add", "kept"]);
    ok(a, &["sync"]);
    let key_before = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    // The commit never lands, and neither the abort after it nor `me`
    // answers: the server still has the rotation begun.
    proxy.fail("rotate/commit", Fault::Refuse);
    proxy.fail("rotate/abort", Fault::Refuse);
    proxy.fail_after("account/api/me", Fault::Refuse, 1);
    let out = run(a, &["key", "rotate", "--yes"], &password_line());
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(out.stderr.contains("Couldn't tell"), "{}", out.all());
    remember_secret(&words_in(&out.stdout));
    proxy.heal();
    // The account still shows the old id, but only an abort makes that
    // final: sync (off a terminal, so no password) keeps the key and says
    // how to drop it. The begun rotation blocks this device's changes.
    ok(a, &["add", "blocked"]);
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("Run `velvet key rotate --abort`"),
        "{}",
        out.all()
    );
    assert!(
        out.stderr
            .contains("Sync paused: your encryption key is being replaced."),
        "{}",
        out.all()
    );
    assert!(a.join("encryption.key.pending").exists());
    // `--abort` drops the rotation, then settles the key: the old one stays.
    let out = run(a, &["key", "rotate", "--abort"], &password_line());
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(!a.join("encryption.key.pending").exists());
    assert_eq!(
        std::fs::read_to_string(a.join("encryption.key")).unwrap(),
        key_before
    );
    ok(a, &["sync"]);
    let e = engine();
    let old = Account {
        key: parse_key(&key_before).unwrap().key,
        ..acct.clone()
    };
    block_on(e.sync(old.config(false))).unwrap();
    assert_eq!(titles(&e), ["blocked", "kept"]);
}

// --- The cross-account question (a device with tasks signs in to another
// account). Off a terminal there is no prompt: a flag answers it, else the
// login is refused.

const ADD_FLAG: &str = "--add-local-tasks";
const REMOVE_FLAG: &str = "--remove-local-tasks";

/// A CLI device signed in to account A with one synced task, then signed out
/// (its data kept).
fn signed_out_device_with_task(srv: &VelvetServer, title: &str) -> (tempfile::TempDir, Account) {
    let (d, acct, _) = cli_device(srv);
    ok(d.path(), &["add", title]);
    ok(d.path(), &["sync"]);
    ok(d.path(), &["logout"]);
    (d, acct)
}

/// What account `b` holds, read with `key`.
fn server_titles(b: &Account, key: &EncryptionKey) -> Vec<String> {
    let check = engine();
    let acct = Account {
        key: key.clone(),
        ..b.clone()
    };
    block_on(check.sync(acct.config(false))).unwrap();
    titles(&check)
}

/// The refusal of a login that needed the answer.
fn assert_asked(out: &Out) {
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("This device has tasks from another account")
            && out
                .stderr
                .contains("The tasks on this device last synced with")
            && out.stderr.contains(ADD_FLAG)
            && out.stderr.contains(REMOVE_FLAG),
        "{}",
        out.all()
    );
}

#[test]
fn login_to_another_account_asks_before_adding_tasks() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct_a) = signed_out_device_with_task(&srv, "mine");
    let a = a.path();
    let b = new_account(&srv);
    let before = account_json(a);
    let out = login(a, &srv.url, &b.email, &[""], &[]);
    assert_asked(&out);
    assert!(out.stderr.contains(&acct_a.email), "{}", out.all());
    // Nothing was signed in, saved or uploaded; B's server is still empty.
    assert!(!a.join("session.token").exists());
    assert_eq!(account_json(a), before);
    assert_eq!(cli_titles(a), ["mine"]);
    assert!(server_titles(&b, &b.key).is_empty());
    let sessions = block_on(api(&b).sessions(&b.session)).unwrap();
    assert_eq!(sessions.len(), 1, "the new session isn't left behind");
    // The same account again needs no answer.
    login_ok(a, &srv.url, &acct_a.email, &[], &[]);
    assert_eq!(cli_titles(a), ["mine"]);
}

#[test]
fn add_local_tasks_flag_uploads_them() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, _) = signed_out_device_with_task(&srv, "mine");
    let a = a.path();
    let b = new_account(&srv);
    let out = login_ok(a, &srv.url, &b.email, &[""], &[ADD_FLAG]);
    let key = parse_key(&words_in(&out.stdout)).unwrap().key;
    assert_eq!(server_titles(&b, &key), ["mine"]);
    assert_eq!(cli_titles(a), ["mine"]);
    // The account's uid and email are what the device stored.
    let uid = block_on(api(&b).me(&b.session)).unwrap().uid;
    assert!(uid.is_some());
    let last: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(a.join("last_account.json")).unwrap())
            .unwrap();
    assert_eq!(last["uid"], uid.unwrap().to_string());
    assert_eq!(last["email"], b.email);
}

/// `velvet export` of `data` in a file, and that restored into a new data dir.
fn restored_from(data: &Path) -> tempfile::TempDir {
    let new = tempfile::tempdir().unwrap();
    let file = new.path().join("backup.json");
    std::fs::write(&file, ok(data, &["export"])).unwrap();
    ok(new.path(), &["restore", file.to_str().unwrap()]);
    new
}

#[test]
fn a_restored_device_fills_an_empty_account() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    ok(a, &["add", "kept"]);
    let gone = ok(a, &["add", "gone"]).trim().to_string();
    ok(a, &["rm", &gone]);
    let b = restored_from(a);
    let b = b.path();

    let acct = new_account(&srv);
    let out = login_ok(b, &srv.url, &acct.email, &[""], &[]);
    let words = words_in(&out.stdout);
    let c = tempfile::tempdir().unwrap();
    let c = c.path();
    login_ok(c, &srv.url, &acct.email, &[&words], &[]);
    assert_eq!(cli_titles(c), ["kept"]);
    // The deleted one came along as deleted.
    let exported: serde_json::Value = serde_json::from_str(&ok(c, &["export"])).unwrap();
    let records = exported["records"].as_array().unwrap();
    let deleted = records.iter().find(|r| r["uuid"] == gone.as_str()).unwrap();
    assert_eq!(deleted["data"]["status"], "deleted");
}

#[test]
fn a_restored_device_merges_into_an_account_with_tasks() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, acct, words) = cli_device(&srv);
    let a = a.path();
    ok(a, &["add", "kept"]);
    let later = ok(a, &["add", "deleted later"]).trim().to_string();
    ok(a, &["add", "old title"]);
    let gone = ok(a, &["add", "gone before"]).trim().to_string();
    ok(a, &["rm", &gone]);
    ok(a, &["sync"]);
    let b = restored_from(a);
    let b = b.path();
    let c = restored_from(a);
    let c = c.path();
    ok(c, &["add", "added on c"]);
    // What happens to the account after the backups.
    let renamed = json(a, &["show"])["open"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["task"]["title"] == "old title")
        .map(|n| n["task"]["id"].as_str().unwrap().to_string())
        .unwrap();
    ok(a, &["edit", &renamed, "--title", "new title"]);
    ok(a, &["rm", &later]);
    ok(a, &["add", "since"]);
    ok(a, &["sync"]);

    // With nothing of its own there is nothing to ask. The account's later
    // changes and deletions stay.
    login_ok(b, &srv.url, &acct.email, &[&words], &[]);
    let want = ["kept", "new title", "since"];
    assert_eq!(cli_titles(b), want);

    // With a task of its own it asks, as any device does.
    let out = login(c, &srv.url, &acct.email, &[&words], &[]);
    assert_eq!(out.code, 1, "asks how to join:\n{}", out.all());
    assert!(out.stderr.contains("--merge"), "{}", out.all());
    login_ok(c, &srv.url, &acct.email, &[&words], &["--merge"]);
    let want = ["added on c", "kept", "new title", "since"];
    assert_eq!(cli_titles(c), want);
    ok(a, &["sync"]);
    assert_eq!(cli_titles(a), want);
}

#[test]
fn a_restored_device_merges_into_an_account_with_other_tasks() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    ok(a, &["add", "mine"]);
    let gone = ok(a, &["add", "gone"]).trim().to_string();
    ok(a, &["rm", &gone]);
    let b = restored_from(a);
    let b = b.path();
    let acct = new_account(&srv);
    let other = engine();
    add(&other, "theirs");
    block_on(other.sync(acct.config(false))).unwrap();
    let words = acct.key.to_words();
    login_ok(b, &srv.url, &acct.email, &[&words], &["--merge"]);
    assert_eq!(cli_titles(b), ["mine", "theirs"]);
    block_on(other.sync(acct.config(false))).unwrap();
    assert_eq!(titles(&other), ["mine", "theirs"]);
}

/// Another account on the same server, with tasks: its key wasn't replaced,
/// and `--rejoin` would be refused.
#[test]
fn adding_to_an_account_with_tasks_doesnt_suggest_rejoin() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, _) = signed_out_device_with_task(&srv, "mine");
    let a = a.path();
    let b = new_account(&srv);
    let other = engine();
    add(&other, "theirs");
    block_on(other.sync(b.config(false))).unwrap();
    let words = b.key.to_words();
    let out = login(a, &srv.url, &b.email, &[&words], &[ADD_FLAG]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        !out.stderr.contains("--rejoin") && !out.stderr.contains("key was probably replaced"),
        "{}",
        out.all()
    );
    assert!(
        out.stderr.contains("--add-local-tasks and --merge"),
        "{}",
        out.all()
    );
    assert_eq!(cli_titles(a), ["mine"]);
    // What it suggests works.
    login_ok(a, &srv.url, &b.email, &[&words], &[ADD_FLAG, "--merge"]);
    assert_eq!(cli_titles(a), ["mine", "theirs"]);
}

#[test]
fn remove_local_tasks_flag_clears_then_signs_in() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let (a, _) = signed_out_device_with_task(&srv, "mine");
    let a = a.path();
    let b = new_account(&srv);
    let out = login_ok(a, &srv.url, &b.email, &[""], &[REMOVE_FLAG]);
    let key = parse_key(&words_in(&out.stdout)).unwrap().key;
    assert!(server_titles(&b, &key).is_empty());
    assert!(cli_titles(a).is_empty());
    assert!(a.join("session.token").exists());
    assert_eq!(account_json(a)["email"], b.email);
}

#[test]
fn remove_local_tasks_excludes_the_flags_that_keep_them() {
    let d = tempfile::tempdir().unwrap();
    for other in ["--upload", "--merge", "--rejoin"] {
        let out = run(
            d.path(),
            &[
                "login",
                "--server",
                "http://127.0.0.1:1",
                REMOVE_FLAG,
                other,
            ],
            "",
        );
        assert_ne!(out.code, 0, "{other}");
        assert!(
            out.stderr.contains("cannot be used with"),
            "{other}: {}",
            out.all()
        );
    }
    for other in ["--merge", "--rejoin"] {
        let out = run(d.path(), &["join", "x", REMOVE_FLAG, other], "");
        assert_ne!(out.code, 0, "{other}");
        assert!(
            out.stderr.contains("cannot be used with"),
            "{other}: {}",
            out.all()
        );
    }
}

#[test]
fn the_two_local_task_flags_exclude_each_other() {
    let d = tempfile::tempdir().unwrap();
    let out = run(
        d.path(),
        &[
            "login",
            "--server",
            "http://127.0.0.1:1",
            ADD_FLAG,
            REMOVE_FLAG,
        ],
        "",
    );
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("cannot be used with"), "{}", out.all());
    let out = run(d.path(), &["join", "x", ADD_FLAG, REMOVE_FLAG], "");
    assert_ne!(out.code, 0);
    assert!(out.stderr.contains("cannot be used with"), "{}", out.all());
}

#[test]
fn same_account_after_key_rotation_does_not_ask() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let acct = new_account(&srv);
    let ea = engine();
    add(&ea, "shared");
    block_on(ea.sync(acct.config(false))).unwrap();
    let b = tempfile::tempdir().unwrap();
    let b = b.path();
    login_ok(b, &srv.url, &acct.email, &[&acct.key.to_words()], &[]);
    assert_eq!(cli_titles(b), ["shared"]);
    // Another device replaces the key: the client id changes, the uid not.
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
    block_on(api(&acct).rotate_commit(&acct.session, &acct.password)).unwrap();
    let out = login_ok(b, &srv.url, &acct.email, &[&new_key.to_words()], &[]);
    assert!(
        !out.all().contains("tasks from another account"),
        "{}",
        out.all()
    );
    assert_eq!(cli_titles(b), ["shared"]);
}

#[test]
fn local_only_device_never_asks() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    ok(d, &["add", "local"]);
    let b = new_account(&srv);
    let out = login_ok(d, &srv.url, &b.email, &[""], &[]);
    assert!(!out.all().contains("another account"), "{}", out.all());
    let key = parse_key(&words_in(&out.stdout)).unwrap().key;
    assert_eq!(server_titles(&b, &key), ["local"]);
}

/// A reverse proxy to `upstream` (a server URL) that drops `"uid"` from
/// every JSON answer: a 0.5 server, for a test. Returns the proxy's URL.
fn proxy_without_uid(upstream: &str) -> String {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    let up_host = host(upstream);
    let path = upstream
        .split_once("://")
        .map_or("", |(_, r)| r.find('/').map_or("", |i| &r[i..]))
        .to_string();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}{path}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let up_host = up_host.clone();
            std::thread::spawn(move || {
                let mut client = client;
                // The request: head, then Content-Length bytes.
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let end = loop {
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    match client.read(&mut chunk) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&buf[..end]).to_string();
                let len = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while buf.len() < end + len {
                    match client.read(&mut chunk) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let mut req = String::new();
                for (i, l) in head.trim_end().lines().enumerate() {
                    let lower = l.to_ascii_lowercase();
                    if i > 0 && (lower.starts_with("connection:") || lower.starts_with("host:")) {
                        continue;
                    }
                    req.push_str(l);
                    req.push_str("\r\n");
                }
                req.push_str(&format!("Host: {up_host}\r\nConnection: close\r\n\r\n"));
                let Ok(mut up) = TcpStream::connect(&up_host) else {
                    return;
                };
                let _ = up.write_all(req.as_bytes());
                let _ = up.write_all(&buf[end..end + len]);
                let mut resp = Vec::new();
                let _ = up.read_to_end(&mut resp);
                let Some(split) = resp
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                    .map(|i| i + 4)
                else {
                    return;
                };
                let (rhead, body) = resp.split_at(split);
                let rhead = String::from_utf8_lossy(rhead).to_string();
                let json_body = serde_json::from_slice::<serde_json::Value>(body)
                    .ok()
                    .filter(|v| {
                        v.get("uid").is_some() && !rhead.to_ascii_lowercase().contains("chunked")
                    });
                let out = match json_body {
                    Some(mut v) => {
                        v.as_object_mut().unwrap().remove("uid");
                        let body = serde_json::to_vec(&v).unwrap();
                        let mut h = String::new();
                        for l in rhead.trim_end().lines() {
                            if !l.to_ascii_lowercase().starts_with("content-length:") {
                                h.push_str(l);
                                h.push_str("\r\n");
                            }
                        }
                        h.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
                        [h.into_bytes(), body].concat()
                    }
                    None => resp.clone(),
                };
                let _ = client.write_all(&out);
            });
        }
    });
    url
}

#[test]
fn missing_uid_from_an_old_server_falls_back() {
    let Some(srv) = spawn_velvet_server() else {
        return;
    };
    let old = proxy_without_uid(&srv.url);
    // Sanity: the proxy really hides the uid.
    let acct_a = new_account(&srv);
    let me = block_on(
        AccountApi::new(
            velvet_core::sync::ServerUrl::parse(&old).unwrap(),
            ReqwestHttp::new().unwrap(),
        )
        .me(&acct_a.session),
    )
    .unwrap();
    assert_eq!(me.uid, None);

    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &old, &acct_a.email, &[""], &[]);
    let last: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(a.join("last_account.json")).unwrap())
            .unwrap();
    assert!(last.get("uid").is_none(), "{last}");
    ok(a, &["add", "mine"]);
    ok(a, &["sync"]);
    ok(a, &["logout"]);
    // The same account: its client id matches, so no question.
    login_ok(a, &old, &acct_a.email, &[], &[]);
    ok(a, &["logout"]);
    // Another account: the client id differs, so it asks.
    let b = new_account(&srv);
    assert_asked(&login(a, &old, &b.email, &[""], &[]));
    assert_eq!(cli_titles(a), ["mine"]);
    assert!(server_titles(&b, &b.key).is_empty());
    // A device upgraded from 0.5 has no last_account.json, only its client
    // id and account.json: the same fallback, naming account.json's email.
    std::fs::remove_file(a.join("last_account.json")).unwrap();
    let out = login(a, &srv.url, &b.email, &[""], &[]);
    assert_asked(&out);
    assert!(out.stderr.contains(&acct_a.email), "{}", out.all());
}
