mod common;

use common::*;
use prio_core::test_support::{Account, PrioServer, redirect_server, spawn_prio_server};
use std::path::Path;

// The hidden legacy commands (`key-set`, `key-generate`) and a bare-key
// `sync` still use the plain route, so their tests use key
// format 1 accounts with Allow Taskwarrior on. The server, upload and move
// tests sign in (`prio login`) and sync the session route. Each test has its
// own prio-server; they are skipped locally when the binary is missing
// (`cargo build -p prio-server`).

/// A key format 1 account on `srv` ([`Account::legacy`]).
fn legacy(srv: &PrioServer) -> Account {
    block_on(Account::legacy(srv))
}

/// The `prio1:` key of a new key format 1 account on `srv`.
fn legacy_key(srv: &PrioServer) -> String {
    legacy(srv).legacy_key().encode()
}

/// `a`'s client id and key, as a new account on `srv` without data there
/// (a server it moves to).
fn legacy_on(a: &Account, srv: &PrioServer) -> Account {
    block_on(a.legacy_on(srv))
}

fn prio(data: &Path, args: &[&str]) -> String {
    ok(data, args)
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
        let o = run_env(c.path(), &["sync"], "", &[("PRIO_SYNC_KEY", &key)]);
        assert_eq!(o.code, 0, "{}", o.all());
        assert!(prio(c.path(), &["show", "Work"]).contains("Buy milk"));
    }
}

/// `prio login` with the prio1 key's words as the key, on `data`.
fn login_legacy(data: &Path, srv: &PrioServer, acct: &Account, extra: &[&str]) -> Out {
    let words = acct.key.to_words();
    login(data, &srv.url, &acct.email, &[&words], extra)
}

#[test]
fn login_without_flag_errors_when_both_have_data() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(a.path(), &["add", "from a"]);
    let acct = legacy(&srv);
    prio(a.path(), &["key-set", &acct.legacy_key().encode()]);
    prio(a.path(), &["sync"]);
    prio(b.path(), &["add", "from b"]);
    let out = login_legacy(b.path(), &srv, &acct, &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("This account already has tasks and so does this device: rerun `prio login` with --rejoin"),
        "{}",
        out.all()
    );
    assert!(!b.path().join("session.token").exists());
}

#[test]
fn login_merge_flag_merges() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(a.path(), &["add", "from a"]);
    let acct = legacy(&srv);
    prio(a.path(), &["key-set", &acct.legacy_key().encode()]);
    prio(a.path(), &["sync"]);
    prio(b.path(), &["add", "from b"]);
    let out = login_legacy(b.path(), &srv, &acct, &["--merge"]);
    assert_eq!(out.code, 0, "{}", out.all());
    let shown = prio(b.path(), &["show"]);
    assert!(
        shown.contains("from a") && shown.contains("from b"),
        "{shown}"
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
    assert!(fail(a.path(), &["done", "abcdef"]).contains("no task matches"));
}

#[test]
fn huge_or_negative_reminder_hours_error_without_panic() {
    let a = tempfile::tempdir().unwrap();
    for h in ["99999999999", "-5"] {
        fail(a.path(), &["reminders", "--hours", h]);
    }
}

#[test]
fn key_generate_refuses_existing_key() {
    let a = tempfile::tempdir().unwrap();
    prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    );
    fail(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    );
}

#[test]
fn unreadable_key_file_is_not_reported_as_missing() {
    let a = tempfile::tempdir().unwrap();
    // A directory in place of the key file: a real read error, not NotFound.
    std::fs::create_dir(a.path().join("sync.key")).unwrap();
    assert!(fail(a.path(), &["sync"]).contains("could not read sync key file"));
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
    let out = ok_in(b.path(), &["key-set", "-"], &format!("  {key}\n"));
    assert!(out.contains("sync key saved"), "{out}");
    assert!(!out.contains(&key));
    let saved = std::fs::read_to_string(b.path().join("sync.key")).unwrap();
    assert_eq!(saved, key);
}

/// `prio join` takes pairing codes, not keys: a bare key changes nothing.
#[test]
fn join_with_a_bare_key_stores_nothing() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(b.path(), &["add", "from b"]);
    let key = prio(
        a.path(),
        &["key-generate", "--server", "http://127.0.0.1:1"],
    )
    .trim()
    .to_string();
    let err = fail(b.path(), &["join", &key, "--keep-server"]);
    assert!(err.contains("Use `prio login` with a key"), "{err}");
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
    assert!(err.contains("prio login"), "{err}");
}

#[test]
fn legacy_dir_without_last_client_rebuilds_on_account_switch() {
    let Some(srv) = spawn_prio_server(false) else {
        return;
    };
    let y = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    prio(y.path(), &["add", "on y"]);
    let ay = legacy(&srv);
    prio(y.path(), &["key-set", &ay.legacy_key().encode()]);
    prio(y.path(), &["sync"]);
    // A device that synced with account X before last_client_id existed.
    prio(b.path(), &["add", "legacy task"]);
    let kx = legacy_key(&srv);
    prio(b.path(), &["key-set", &kx]);
    assert!(!b.path().join("last_client_id").exists());
    let out = login_legacy(b.path(), &srv, &ay, &["--merge"]);
    assert_eq!(out.code, 0, "{}", out.all());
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

#[test]
fn legacy_server_show_and_set() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    assert!(fail(a, &["server"]).contains("no server set"));
    assert!(fail(a, &["key-generate"]).contains("no server set"));
    // Without a session `prio server <url>` sets the plain route's server.
    // It answers only for an account's client id, so a key comes first; the
    // device then counts as synced before, hence --upload.
    prio(a, &["key-set", &legacy_key(&s)]);
    let out = prio(a, &["server", &s.url, "--upload"]);
    assert!(
        out.contains("No Prio data for your account at this address."),
        "{out}"
    );
    assert_eq!(prio(a, &["server"]).trim(), s.url);
    assert_eq!(saved_server(a), s.url);
    // The hidden key-generate takes the saved server.
    std::fs::remove_file(a.join("sync.key")).unwrap();
    let key = prio(a, &["key-generate"]).trim().to_string();
    assert_eq!(json(a, &["key-info"])["server"], s.url);
    let b = tempfile::tempdir().unwrap();
    prio(b.path(), &["key-set", &key]);
    assert_eq!(prio(b.path(), &["server"]).trim(), s.url);
}

/// `prio --json server <url>` prints one JSON document, probe and sync together.
#[test]
fn server_json_is_one_document() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let key = legacy_key(&s);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["key-set", &key]);
    prio(a, &["add", "from a"]);
    prio(a, &["server", &s.url, "--upload"]);
    let b = tempfile::tempdir().unwrap();
    let b = b.path();
    prio(b, &["key-set", &key]);
    let doc = json(b, &["server", &s.url]);
    assert_eq!(doc["probe"], "has_data", "{doc}");
    assert!(
        doc["changed"].is_boolean() && doc["sent"].is_boolean(),
        "{doc}"
    );
    // Without a URL it shows the saved one, as JSON too.
    assert_eq!(json(b, &["server"])["server"], s.url);
}

/// A server setting that can't be read is reported, not refilled from the key;
/// `prio server <url>` repairs it.
#[test]
fn corrupt_server_setting_is_reported() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["key-set", &legacy_key(&s)]);
    std::fs::write(a.join("server.url"), "not a url\n\n").unwrap();
    let err = fail(a, &["sync"]);
    assert!(
        err.contains("the server setting is unreadable: run prio server <url>"),
        "{err}"
    );
    assert_eq!(
        std::fs::read_to_string(a.join("server.url")).unwrap(),
        "not a url\n\n"
    );
    // Local commands only warn.
    let out = run(a, &["add", "local"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stderr.contains("the server setting is unreadable"),
        "{}",
        out.all()
    );
    assert!(prio(a, &["show"]).contains("local"));
    assert!(fail(a, &["server"]).contains("the server setting is unreadable"));
    prio(a, &["server", &s.url, "--upload"]);
    assert_eq!(saved_server(a), s.url);
}

#[test]
fn fresh_device_login_sets_the_server() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let acct = block_on(Account::new(&s));
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    assert!(fail(a, &["server"]).contains("no server set"));
    login_ok(a, &s.url, &acct.email, &[""], &[]);
    assert_eq!(prio(a, &["server"]).trim(), s.url);
    assert_eq!(saved_server(a), s.url);
    // Signing in again takes the saved server.
    prio(a, &["logout"]);
    let out = run(
        a,
        &["login", "--email", &acct.email],
        &format!("{}\n", prio_core::test_support::TEST_PASSWORD),
    );
    assert_eq!(out.code, 0, "{}", out.all());
    prio(a, &["sync"]);
}

#[test]
fn login_unreachable_leaves_setting() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    use prio_core::test_support::http_server;
    let acct = block_on(Account::new(&s));
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    login_ok(a, &s.url, &acct.email, &[""], &[]);
    let token = std::fs::read_to_string(a.join("session.token")).unwrap();
    let out = login(a, "http://127.0.0.1:1", &acct.email, &[], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("Couldn't reach that address."),
        "{}",
        out.all()
    );
    let html = http_server(|_| {
        "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\n<html>".to_string()
    });
    let out = login(a, &html, &acct.email, &[], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr.contains("That address isn't a Prio server."),
        "{}",
        out.all()
    );
    assert_eq!(saved_server(a), s.url);
    assert_eq!(
        std::fs::read_to_string(a.join("session.token")).unwrap(),
        token
    );
}

#[test]
fn login_no_data_needs_upload() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["add", "from a"]);
    let acct = legacy(&s1);
    let moved = legacy_on(&acct, &s2);
    login_ok(a, &s1.url, &acct.email, &[&acct.key.to_words()], &[]);
    prio(a, &["sync"]);
    let out = login(a, &s2.url, &moved.email, &[], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("This server has no tasks for your account.")
            && out.stderr.contains("--upload"),
        "{}",
        out.all()
    );
    assert_eq!(saved_server(a), s1.url);
    login_ok(a, &s2.url, &moved.email, &[], &["--upload"]);
    assert_eq!(saved_server(a), s2.url);
    // A plain sync now works against the new server.
    let out = prio(a, &["sync"]);
    assert!(out.contains("synced"), "{out}");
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
    let moved = legacy_on(&acct, &s2);
    let words = acct.key.to_words();
    login_ok(a, &s1.url, &acct.email, &[&words], &[]);
    login_ok(b, &s1.url, &acct.email, &[&words], &[]);
    // A moves everything to the second server.
    login_ok(a, &s2.url, &moved.email, &[], &["--upload"]);
    prio(a, &["add", "later on a"]);
    prio(a, &["sync"]);
    // B signs in there: the histories differ.
    let out = login(b, &s2.url, &moved.email, &[], &[]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("This server's tasks don't match this device's.")
            && out.stderr.contains("--rejoin")
            && out.stderr.contains("--keep-server"),
        "{}",
        out.all()
    );
    assert_eq!(saved_server(b), s1.url);
    login_ok(b, &s2.url, &moved.email, &[], &["--keep-server"]);
    let shown = prio(b, &["show"]);
    assert!(
        shown.contains("from a") && shown.contains("later on a"),
        "{shown}"
    );
    assert_eq!(saved_server(b), s2.url);
    prio(b, &["sync"]);
}

#[test]
fn login_upload_refuses_has_data() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    let acct = block_on(Account::new(&s));
    prio(a, &["add", "from a"]);
    login_ok(a, &s.url, &acct.email, &[""], &[]);
    let raw = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    prio(b, &["add", "only on b"]);
    let out = login(b, &s.url, &acct.email, &[raw.trim()], &["--upload"]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert!(
        out.stderr
            .contains("This server already has your account's tasks"),
        "{}",
        out.all()
    );
    assert!(!b.join("session.token").exists());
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
    let acct = block_on(Account::new(&s));
    prio(a, &["add", "from a"]);
    login_ok(a, &s.url, &acct.email, &[""], &[]);
    let raw = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    login_ok(b, &s.url, &acct.email, &[raw.trim()], &[]);
    // B still has the old address.
    std::fs::write(b.join("server.url"), format!("{old}\n\n")).unwrap();
    let out = run(b, &["sync"], "");
    assert_eq!(out.code, 0, "{}", out.all());
    assert!(
        out.stderr.contains(&format!(
            "Your server moved to {}. Prio now syncs there.",
            host(&s.url)
        )),
        "{}",
        out.all()
    );
    assert_eq!(saved_server(b), s.url);
    assert!(prio(b, &["show"]).contains("from a"));
}

/// An unreachable server answers the move check with "no move", but the sync
/// that follows fails, so the check isn't marked done: it asks again next time.
#[test]
fn sync_offline_does_not_mark_the_move_check_done() {
    let Some(s) = spawn_prio_server(false) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    let acct = block_on(Account::new(&s));
    login_ok(a, &s.url, &acct.email, &[""], &[]);
    let dead = "http://127.0.0.1:1";
    std::fs::write(a.join("server.url"), format!("{dead}\n\n")).unwrap();
    let out = run(a, &["sync"], "");
    assert_eq!(out.code, 1, "{}", out.all());
    assert_eq!(saved_server(a), dead);
    let text = std::fs::read_to_string(a.join("server.url")).unwrap();
    assert_eq!(text.lines().nth(1).unwrap_or("").trim(), "", "{text:?}");
}

#[test]
fn bad_redirect_changes_nothing() {
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (a, b) = (a.path(), b.path());
    let acct = block_on(Account::new(&s1));
    prio(a, &["add", "from a"]);
    login_ok(a, &s1.url, &acct.email, &[""], &[]);
    let raw = std::fs::read_to_string(a.join("encryption.key")).unwrap();
    login_ok(b, &s1.url, &acct.email, &[raw.trim()], &[]);
    // Redirects to a server that doesn't hold this session.
    let old = redirect_server(&s2.url);
    std::fs::write(b.join("server.url"), format!("{old}\n\n")).unwrap();
    let out = run(b, &["sync"], "");
    assert!(!out.stderr.contains("moved"), "{}", out.all());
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

/// After an upload that failed once the replica was rebuilt, syncing the
/// signed-in server is refused and the setting stays; signing in to the new
/// server with `--upload` again finishes the upload.
#[test]
fn sync_after_a_failed_upload_is_refused() {
    use prio_core::test_support::{Fault, fault_proxy};
    let (Some(s1), Some(s2)) = (spawn_prio_server(false), spawn_prio_server(false)) else {
        return;
    };
    let proxy = fault_proxy(&s2.url);
    let a = tempfile::tempdir().unwrap();
    let a = a.path();
    prio(a, &["add", "from a"]);
    let acct = legacy(&s1);
    let moved = legacy_on(&acct, &s2);
    login_ok(a, &s1.url, &acct.email, &[&acct.key.to_words()], &[]);
    proxy.fail("add-version", Fault::Refuse);
    let out = login(a, &proxy.url, &moved.email, &[], &["--upload"]);
    assert_eq!(out.code, 1, "{}", out.all());
    assert_eq!(saved_server(a), s1.url, "a failed sign-in saves nothing");

    let err = fail(a, &["sync"]);
    assert!(
        err.contains(&format!(
            "This device's upload to {} hasn't finished",
            proxy.url
        )) && err.contains(&format!("prio login --server {} --upload", proxy.url))
            && err.contains("prio sync --keep-server"),
        "{err}"
    );
    assert_eq!(saved_server(a), s1.url);

    proxy.heal();
    login_ok(a, &proxy.url, &moved.email, &[], &["--upload"]);
    let b = tempfile::tempdir().unwrap();
    login_ok(
        b.path(),
        &proxy.url,
        &moved.email,
        &[&acct.key.to_words()],
        &[],
    );
    assert!(prio(b.path(), &["show"]).contains("from a"));
}
