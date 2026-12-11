use assert_cmd::Command;
use prio_core::test_support::{Account, PrioServer, spawn_prio_server};
use serde_json::Value;
use std::path::Path;

// The CLI still syncs the plain route with `prio1:` keys, so the sync tests
// use key format 1 accounts with Allow Taskwarrior on, each on its own
// prio-server. Skipped locally when the binary is missing
// (`cargo build -p prio-server`).

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

/// A key format 1 account on `srv` ([`Account::legacy`]).
fn legacy(srv: &PrioServer) -> Account {
    block_on(Account::legacy(srv))
}

/// The `prio1:` key of a new key format 1 account on `srv`.
fn legacy_key(srv: &PrioServer) -> String {
    legacy(srv).legacy_key().encode()
}

/// `a` made on `srv` as well, without data there (a server it moves to).
fn legacy_on(a: &Account, srv: &PrioServer) {
    block_on(a.legacy_on(srv));
}

fn prio(data: &Path, args: &[&str]) -> String {
    let out = Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", data)
        .env_remove("PRIO_SYNC_KEY")
        .args(args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).unwrap()
}

fn json(data: &Path, args: &[&str]) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    serde_json::from_str(&prio(data, &all)).expect("valid json")
}

#[test]
fn cli_roundtrip() {
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["list-create", "Work"]);
    let added = json(a, &["add", "Buy milk", "--list", "Work", "--star"]);
    let id = added["Task"].as_str().expect("task id").to_string();

    let view = json(a, &["show", "Work"]);
    assert_eq!(view["open"][0]["task"]["title"], "Buy milk");
    assert_eq!(view["open"][0]["task"]["starred"], true);

    prio(a, &["done", &id[..8]]);
    let view = json(a, &["show", "Work"]);
    assert_eq!(view["open"].as_array().unwrap().len(), 0);
    assert_eq!(view["completed"][0]["title"], "Buy milk");

    let human = prio(a, &["show", "work"]);
    assert!(human.contains("Completed (1)"), "{human}");

    if let Some(srv) = spawn_prio_server(false) {
        prio(a, &["undone", &id[..8]]);
        let key = legacy_key(&srv);
        prio(a, &["key-set", &key]);
        assert!(key.starts_with("prio1:"), "{key}");
        let out = prio(a, &["sync"]);
        assert!(!out.contains(&key));
        assert!(a.join("last_client_id").exists());

        let b = tempfile::tempdir().unwrap();
        let b = b.path();
        let saved = prio(b, &["key-set", &key]);
        assert!(!saved.contains(&key));
        prio(b, &["sync"]);
        let shown = prio(b, &["show", "Work"]);
        assert!(shown.contains("Buy milk"), "{shown}");
        let v = json(b, &["show", "Work"]);
        assert_eq!(v["open"][0]["task"]["starred"], true);
        assert_eq!(v["open"].as_array().unwrap().len(), 1);
        assert_eq!(v["completed"].as_array().unwrap().len(), 0);

        // The PRIO_SYNC_KEY path, with no saved key; no key material on stderr.
        let c = tempfile::tempdir().unwrap();
        let assert = Command::cargo_bin("prio")
            .unwrap()
            .env("PRIO_DATA", c.path())
            .env("PRIO_SYNC_KEY", &key)
            .arg("sync")
            .assert()
            .success();
        let o = assert.get_output();
        let stderr = String::from_utf8_lossy(&o.stderr).to_string();
        let stdout = String::from_utf8_lossy(&o.stdout).to_string();
        let secret = key.trim_start_matches("prio1:");
        assert!(!stderr.contains(secret) && !stdout.contains(secret));
        assert!(prio(c.path(), &["show", "Work"]).contains("Buy milk"));
    }
}

fn fail(data: &Path, args: &[&str]) -> String {
    let out = Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", data)
        .env_remove("PRIO_SYNC_KEY")
        .args(args)
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    String::from_utf8(out).unwrap()
}

#[test]
fn join_without_flag_errors_when_both_have_data() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(a.path(), &["add", "from a"]);
    let key = legacy_key(&srv);
    prio(a.path(), &["key-set", &key]);
    prio(a.path(), &["sync"]);
    prio(b.path(), &["add", "from b"]);
    let err = fail(b.path(), &["join", &key]);
    assert!(
        err.contains("this key already has tasks and so does this device: rerun with --merge, --keep-local (replaces the tasks on the server and your other devices) or --keep-server (discards this device's tasks)"),
        "{err}"
    );
    assert!(!err.contains(key.trim_start_matches("prio1:")));
    assert!(!b.path().join("sync.key").exists());
}

#[test]
fn join_merge_flag_merges() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(a.path(), &["add", "from a"]);
    let key = legacy_key(&srv);
    prio(a.path(), &["key-set", &key]);
    prio(a.path(), &["sync"]);
    prio(b.path(), &["add", "from b"]);
    let out = Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", b.path())
        .env_remove("PRIO_SYNC_KEY")
        .args(["join", "-", "--merge"])
        .write_stdin(format!(
            "{key}
"
        ))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert!(!String::from_utf8(out).unwrap().contains(&key));
    let shown = prio(b.path(), &["show"]);
    assert!(
        shown.contains("from a") && shown.contains("from b"),
        "{shown}"
    );
    assert_eq!(
        std::fs::read_to_string(b.path().join("sync.key")).unwrap(),
        key
    );
    assert!(b.path().join("last_client_id").exists());
    // A later plain sync works and propagates to a.
    prio(b.path(), &["sync"]);
    prio(a.path(), &["sync"]);
    assert!(prio(a.path(), &["show"]).contains("from b"));
}

#[test]
fn join_flags_are_mutually_exclusive() {
    let a = tempfile::tempdir().unwrap();
    let key = prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    for pair in [
        ["--merge", "--keep-local"],
        ["--keep-local", "--keep-server"],
        ["--merge", "--keep-server"],
    ] {
        let err = fail(a.path(), &["join", &key, pair[0], pair[1]]);
        assert!(err.contains("cannot be used with"), "{pair:?}: {err}");
    }
}

/// The views collapse same-name lists, so two matches cannot be reached by
/// name alone. What was reachable: a hard-coded "my tasks" shortcut that
/// shadowed a real list of that name after My Tasks was renamed.
#[test]
fn resolve_list_my_tasks_shortcut_does_not_shadow_named_list() {
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["list-rename", "My Tasks", "Inbox"]);
    prio(a, &["list-create", "My Tasks"]);
    prio(a, &["add", "--list", "my tasks", "x"]);
    assert_eq!(
        json(a, &["show", "My Tasks"])["open"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        json(a, &["show", "Inbox"])["open"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn add_parent_unknown_errors() {
    let a = tempfile::tempdir().unwrap();
    prio(a.path(), &["add", "real"]);
    let err = fail(a.path(), &["add", "--parent", "abcdef12", "x"]);
    assert!(err.contains("no task matches"), "{err}");
    assert!(!prio(a.path(), &["show"]).contains(" x"));
}

#[test]
fn date_must_be_zero_padded() {
    let a = tempfile::tempdir().unwrap();
    for flag in ["--date", "--deadline"] {
        let err = fail(a.path(), &["add", "x", flag, "2026-1-5"]);
        assert!(err.contains("invalid"), "{err}");
        prio(a.path(), &["add", "x", flag, "2026-01-05"]);
    }
    fail(a.path(), &["add", "y", "--date", "2026-01-5T09:00"]);
    prio(a.path(), &["add", "z", "--date", "2026-01-05T09:00"]);
}

#[test]
fn errors_exit_one_with_message() {
    let a = tempfile::tempdir().unwrap();
    Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", a.path())
        .args(["done", "abcdef"])
        .assert()
        .code(1)
        .stderr(predicates::str::contains("no task matches"));
}

#[test]
fn huge_or_negative_reminder_hours_error_without_panic() {
    let a = tempfile::tempdir().unwrap();
    for h in ["99999999999", "-5"] {
        Command::cargo_bin("prio")
            .unwrap()
            .env("PRIO_DATA", a.path())
            .args(["reminders", "--hours", h])
            .assert()
            .code(1);
    }
}

#[test]
fn key_generate_refuses_existing_key() {
    let a = tempfile::tempdir().unwrap();
    prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    );
    Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", a.path())
        .args(["key-generate", "--server", "http://127.0.0.1:1"])
        .assert()
        .code(1);
}

#[test]
fn unreadable_key_file_is_not_reported_as_missing() {
    let a = tempfile::tempdir().unwrap();
    // A directory in place of the key file: a real read error, not NotFound.
    std::fs::create_dir(a.path().join("sync.key")).unwrap();
    Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", a.path())
        .env_remove("PRIO_SYNC_KEY")
        .arg("sync")
        .assert()
        .code(1)
        .stderr(predicates::str::contains("could not read sync key file"));
}

#[test]
fn key_set_reads_key_from_stdin() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let key = prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    assert!(key.starts_with("prio1:"), "{key}");
    let out = Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", b.path())
        .env_remove("PRIO_SYNC_KEY")
        .args(["key-set", "-"])
        .write_stdin(format!("  {key}\n"))
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("sync key saved"), "{out}");
    assert!(!out.contains(&key));
    let saved = std::fs::read_to_string(b.path().join("sync.key")).unwrap();
    assert_eq!(saved, key);
}

#[test]
fn failed_keep_server_join_stores_no_key() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(b.path(), &["add", "from b"]);
    let key = prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    fail(b.path(), &["join", &key, "--keep-server"]);
    assert!(!b.path().join("sync.key").exists());
    assert!(!b.path().join("last_client_id").exists());
    assert!(prio(b.path(), &["show"]).contains("from b"));
}

#[test]
fn sync_refuses_a_key_from_a_different_account() {
    let a = tempfile::tempdir().unwrap();
    let c = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let k1 = prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    let k2 = prio(
        c.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    prio(b.path(), &["key-set", &k1]);
    // Any engine command records the account of the stored key.
    prio(b.path(), &["show"]);
    assert!(b.path().join("last_client_id").exists());
    prio(b.path(), &["key-set", &k2]);
    let err = fail(b.path(), &["sync"]);
    assert!(err.contains("prio join"), "{err}");
}

#[test]
fn legacy_dir_without_last_client_rebuilds_on_account_switch() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let y = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(y.path(), &["add", "on y"]);
    let ky = legacy_key(&srv);
    prio(y.path(), &["key-set", &ky]);
    prio(y.path(), &["sync"]);
    // A device that synced with account X before last_client_id existed.
    prio(b.path(), &["add", "legacy task"]);
    let kx = legacy_key(&srv);
    prio(b.path(), &["key-set", &kx]);
    assert!(!b.path().join("last_client_id").exists());
    prio(b.path(), &["join", &ky, "--merge"]);
    prio(b.path(), &["sync"]);
    prio(y.path(), &["sync"]);
    let shown = prio(y.path(), &["show"]);
    assert!(
        shown.contains("legacy task") && shown.contains("on y"),
        "{shown}"
    );
}

#[test]
fn import_google_lists_repeats_to_recreate() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../prio-core/tests/fixtures/google_takeout_2026.json"
    );
    let want = "Re-create these repeats by hand: Repeat test, Sub repeat";

    let a = tempfile::tempdir().unwrap();
    let text = prio(a.path(), &["import-google", fixture]);
    assert!(
        text.lines().any(|l| l == want),
        "missing repeats line in: {text}"
    );

    let b = tempfile::tempdir().unwrap();
    let out = json(b.path(), &["import-google", fixture]);
    assert_eq!(
        out["repeats"],
        serde_json::json!(["Repeat test", "Sub repeat"])
    );
}

use prio_core::test_support::{http_server, redirect_server};

/// The first line of `server.url`.
fn saved_server(data: &Path) -> String {
    std::fs::read_to_string(data.join("server.url"))
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .to_string()
}

fn prio_both(data: &Path, args: &[&str]) -> (String, String) {
    let out = Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", data)
        .env_remove("PRIO_SYNC_KEY")
        .args(args)
        .assert()
        .success()
        .get_output()
        .clone();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn server_show_and_set() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    assert!(fail(a, &["server"]).contains("no server set: use `prio server <url>`"));
    assert!(fail(a, &["key-generate"]).contains("no server set"));
    // The plain route answers only for an account's client id, so a key
    // comes first; the device then counts as synced before, hence --upload.
    prio(a, &["key-set", &legacy_key(&s)]);
    let out = prio(a, &["server", &s.url, "--upload"]);
    assert!(
        out.contains("No Prio data for your account at this address."),
        "{out}"
    );
    assert_eq!(prio(a, &["server"]).trim(), s.url);
    assert_eq!(saved_server(a), s.url);
    // The saved server is the key's server.
    std::fs::remove_file(a.join("sync.key")).unwrap();
    let key = prio(a, &["key-generate"]).trim().to_string();
    assert_eq!(json(a, &["key-info"])["server"], s.url);
    let b = tempfile::tempdir().unwrap();
    prio(b.path(), &["key-set", &key]);
    assert_eq!(prio(b.path(), &["server"]).trim(), s.url);
}

#[test]
fn server_set_unreachable_leaves_setting() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    // key-set saves the key's server.
    prio(a, &["key-set", &legacy_key(&s)]);
    let err = fail(a, &["server", "http://127.0.0.1:1"]);
    assert!(err.contains("Couldn't reach that address."), "{err}");
    let html = http_server(|_| {
        "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\n<html>".to_string()
    });
    let err = fail(a, &["server", &html]);
    assert!(
        err.contains("That address isn't a Prio sync server."),
        "{err}"
    );
    assert_eq!(saved_server(a), s.url);
}

#[test]
fn server_no_data_needs_upload() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["add", "from a"]);
    let acct = legacy(&s1);
    legacy_on(&acct, &s2);
    prio(a, &["key-set", &acct.legacy_key().encode()]);
    prio(a, &["sync"]);
    let err = fail(a, &["server", &s2.url]);
    assert!(
        err.contains("No Prio data for your account at this address.") && err.contains("--upload"),
        "{err}"
    );
    assert_eq!(saved_server(a), s1.url);
    prio(a, &["server", &s2.url, "--upload"]);
    assert_eq!(saved_server(a), s2.url);
    // Plain sync now works against the new server.
    prio(a, &["sync"]);
}

#[test]
fn upload_then_other_device_keep_server() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    prio(a, &["add", "from a"]);
    let acct = legacy(&s1);
    legacy_on(&acct, &s2);
    let key = acct.legacy_key().encode();
    prio(a, &["key-set", &key]);
    prio(a, &["sync"]);
    prio(b, &["key-set", &key]);
    prio(b, &["sync"]);
    // A moves everything to the second server.
    prio(a, &["server", &s2.url, "--upload"]);
    prio(a, &["add", "later on a"]);
    prio(a, &["sync"]);
    // B points at it: the histories differ.
    let err = fail(b, &["server", &s2.url]);
    assert!(
        err.contains("This server's tasks don't match this device's. Choose which to keep.")
            && err.contains("prio join --keep-server"),
        "{err}"
    );
    assert_eq!(saved_server(b), s2.url);
    assert!(!err.contains(key.trim_start_matches("prio1:")));
    prio(b, &["join", &key, "--keep-server"]);
    let shown = prio(b, &["show"]);
    assert!(
        shown.contains("from a") && shown.contains("later on a"),
        "{shown}"
    );
    prio(b, &["sync"]);
}

#[test]
fn server_upload_refuses_has_data() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    prio(a, &["add", "from a"]);
    let key = legacy_key(&s);
    prio(a, &["key-set", &key]);
    prio(a, &["sync"]);
    prio(b, &["key-set", &key]);
    prio(b, &["add", "only on b"]);
    let err = fail(b, &["server", &s.url, "--upload"]);
    assert!(
        err.contains("this server already has data for your account; use join instead"),
        "{err}"
    );
    assert!(prio(b, &["show"]).contains("only on b"));
    prio(a, &["sync"]);
    assert!(prio(a, &["show"]).contains("from a"));
}

#[test]
fn existing_device_fills_server_offline() {
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["key-generate", "--server", "http://127.0.0.1:1"]);
    std::fs::remove_file(a.join("server.url")).unwrap();
    assert_eq!(prio(a, &["server"]).trim(), "http://127.0.0.1:1");
    std::fs::remove_file(a.join("server.url")).unwrap();
    assert_eq!(json(a, &["key-info"])["server"], "http://127.0.0.1:1");
    assert_eq!(saved_server(a), "http://127.0.0.1:1");
}

#[test]
fn sync_follows_a_move() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let old = redirect_server(&s.url);
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    prio(a, &["add", "from a"]);
    let key = legacy_key(&s);
    prio(a, &["key-set", &key]);
    prio(a, &["sync"]);
    prio(b, &["key-set", &key]);
    std::fs::write(b.join("server.url"), format!("{old}\n\n")).unwrap();
    let (_, err) = prio_both(b, &["sync"]);
    // The host alone: the URL also has a path (/sync).
    let host = s
        .url
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap();
    assert!(
        err.contains(&format!(
            "Your server moved to {host}. Prio now syncs there."
        )),
        "{err}"
    );
    assert_eq!(saved_server(b), s.url);
    assert!(prio(b, &["show"]).contains("from a"));
}

#[test]
fn bad_redirect_changes_nothing() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    let key = legacy_key(&s1);
    prio(a, &["key-set", &key]);
    prio(a, &["add", "from a"]);
    prio(a, &["sync"]);
    // Redirects to a server that does not hold this account.
    let old = redirect_server(&s2.url);
    prio(b, &["key-set", &key]);
    std::fs::write(b.join("server.url"), format!("{old}\n\n")).unwrap();
    let out = Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", b)
        .env_remove("PRIO_SYNC_KEY")
        .arg("sync")
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&out.stderr).contains("moved"));
    assert_eq!(saved_server(b), old);
}

#[test]
fn key_info_never_shows_key() {
    let a = tempfile::tempdir().unwrap();
    let key = prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    let secret = key.trim_start_matches("prio1:");
    let info = json(a.path(), &["key-info"]);
    assert_eq!(info["server"], "http://127.0.0.1:1");
    let client = info["client_id"].as_str().unwrap().to_string();
    assert_eq!(client.len(), 36, "{client}");
    assert!(info.get("url").is_none());
    let human = prio(a.path(), &["key-info"]);
    assert!(human.contains("server: http://127.0.0.1:1"), "{human}");
    assert!(human.contains(&format!("client id: {client}")), "{human}");
    assert!(!human.contains(secret) && !info.to_string().contains(secret));
    let none = tempfile::tempdir().unwrap();
    assert!(fail(none.path(), &["key-info"]).contains("no sync key"));
}

#[test]
fn key_url_is_gone() {
    let a = tempfile::tempdir().unwrap();
    let err = fail(a.path(), &["key-url", "https://tasks.example.com/sync"]);
    assert!(err.contains("unrecognized subcommand"), "{err}");
}

/// After an upload that failed once the replica was rebuilt, the old server
/// is refused (by `server`, `sync` and `join`) and the setting stays; the
/// next sync to the new server finishes the upload.
#[test]
fn server_after_a_failed_upload_is_refused() {
    use prio_core::test_support::{Fault, fault_proxy};
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let proxy = fault_proxy(&s2.url);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["add", "from a"]);
    let acct = legacy(&s1);
    legacy_on(&acct, &s2);
    let key = acct.legacy_key().encode();
    prio(a, &["key-set", &key]);
    prio(a, &["sync"]);
    proxy.fail("add-version", Fault::Refuse);
    fail(a, &["server", &proxy.url, "--upload"]);
    assert_eq!(saved_server(a), proxy.url);

    let err = fail(a, &["server", &s1.url]);
    assert!(
        err.contains(&format!(
            "This device's upload to {} hasn't finished",
            proxy.url
        )) && err.contains(&format!("prio server {} --upload", proxy.url))
            && err.contains("prio join --keep-server"),
        "{err}"
    );
    assert!(!err.contains(key.trim_start_matches("prio1:")));
    assert_eq!(saved_server(a), proxy.url, "the refused server isn't saved");
    let err = fail(a, &["join", &key, "--server", &s1.url]);
    assert!(err.contains("hasn't finished"), "{err}");
    assert_eq!(saved_server(a), proxy.url);

    proxy.heal();
    prio(a, &["sync"]);
    let b = tempfile::tempdir().unwrap();
    prio(b.path(), &["join", &key, "--server", &proxy.url]);
    assert!(prio(b.path(), &["show"]).contains("from a"));
}
