//! `velvet export --taskwarrior` and `velvet import-taskwarrior`, on temp data dirs.

mod common;

use common::*;

const TASKS: &str = r#"[
{"description":"one","status":"pending","entry":"20231114T221320Z","modified":"20231114T221320Z","uuid":"11111111-1111-4111-8111-111111111111","tags":["home"],"urgency":3},
{"description":"two","status":"pending","entry":"20231114T221330Z","modified":"20231114T221330Z","uuid":"22222222-2222-4222-8222-222222222222","est":"3h"}
]"#;

#[test]
fn export_prints_an_array_and_backup_is_unchanged() {
    let d = tempfile::tempdir().unwrap();
    ok(d.path(), &["add", "Buy milk"]);
    let tw: serde_json::Value =
        serde_json::from_str(&ok(d.path(), &["export", "--taskwarrior"])).unwrap();
    let a = tw.as_array().unwrap();
    assert_eq!(a.len(), 1, "{tw}");
    assert_eq!(a[0]["description"], "Buy milk");
    let backup: serde_json::Value = serde_json::from_str(&ok(d.path(), &["export"])).unwrap();
    assert_eq!(backup["format"], "velvet-backup");
}

#[test]
fn import_adds_then_reports_already_here() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("tw.json");
    std::fs::write(&f, TASKS).unwrap();
    let f = f.to_str().unwrap();
    let out = ok(d.path(), &["import-taskwarrior", f, "--yes"]);
    assert!(out.contains("Added 2 tasks; 0 were already here."), "{out}");
    let out = ok(d.path(), &["import-taskwarrior", f, "--yes"]);
    assert!(out.contains("Added 0 tasks; 2 were already here."), "{out}");
    let tw: serde_json::Value =
        serde_json::from_str(&ok(d.path(), &["export", "--taskwarrior"])).unwrap();
    assert_eq!(tw.as_array().unwrap().len(), 2);
}

#[test]
fn import_without_yes_and_without_a_terminal_refuses() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("tw.json");
    std::fs::write(&f, TASKS).unwrap();
    let out = run(
        d.path(),
        &["import-taskwarrior", f.to_str().unwrap()],
        "y\n",
    );
    assert_ne!(out.code, 0, "{}", out.all());
    assert!(out.stdout.contains("2 new tasks"), "{}", out.all());
    assert!(out.all().contains("--yes"), "{}", out.all());
    let tw: serde_json::Value =
        serde_json::from_str(&ok(d.path(), &["export", "--taskwarrior"])).unwrap();
    assert!(tw.as_array().unwrap().is_empty());
}
