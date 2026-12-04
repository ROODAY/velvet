use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;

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

    if let Some(url) = prio_core::test_support::sync_url() {
        prio(a, &["undone", &id[..8]]);
        let key = prio(a, &["key-generate", &url]);
        let key = key.trim().to_string();
        assert!(key.starts_with("prio1:"), "{key}");
        let out = prio(a, &["sync"]);
        assert!(!out.contains(&key));

        let b = tempfile::tempdir().unwrap();
        let b = b.path();
        let saved = prio(b, &["key-set", &key]);
        assert!(!saved.contains(&key));
        prio(b, &["sync"]);
        let shown = prio(b, &["show", "Work"]);
        assert!(shown.contains("Buy milk"), "{shown}");
    }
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
    prio(a.path(), &["key-generate", "http://127.0.0.1:1"]);
    Command::cargo_bin("prio")
        .unwrap()
        .env("PRIO_DATA", a.path())
        .args(["key-generate", "http://127.0.0.1:1"])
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
    let key = prio(a.path(), &["key-generate", "http://127.0.0.1:1"])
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
