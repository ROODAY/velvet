//! The move of Prio's `prio-cli` data folder to `velvet-cli`. `files.rs` is a
//! module of the binary, so it is compiled into this test directly.

#[allow(dead_code)]
#[path = "../src/files.rs"]
mod files;

use files::{MigrateOutcome, migrate_from_prio};
use std::fs;

#[test]
fn cli_moves_prio_folder_when_velvet_missing() {
    let root = tempfile::tempdir().unwrap();
    let (old, new) = (root.path().join("prio-cli"), root.path().join("velvet-cli"));
    fs::create_dir(&old).unwrap();
    fs::write(old.join("encryption.key"), "secret").unwrap();
    assert_eq!(
        migrate_from_prio(&old, &new).unwrap(),
        MigrateOutcome::Moved
    );
    assert_eq!(
        fs::read_to_string(new.join("encryption.key")).unwrap(),
        "secret"
    );
    assert!(!old.exists());
}

#[test]
fn cli_leaves_both_when_both_exist() {
    let root = tempfile::tempdir().unwrap();
    let (old, new) = (root.path().join("prio-cli"), root.path().join("velvet-cli"));
    fs::create_dir(&old).unwrap();
    fs::create_dir(&new).unwrap();
    fs::write(old.join("a"), "old").unwrap();
    fs::write(new.join("b"), "new").unwrap();
    assert_eq!(
        migrate_from_prio(&old, &new).unwrap(),
        MigrateOutcome::BothExist
    );
    assert_eq!(fs::read_to_string(old.join("a")).unwrap(), "old");
    assert_eq!(fs::read_to_string(new.join("b")).unwrap(), "new");
    assert!(!old.join("b").exists() && !new.join("a").exists());
}

#[test]
fn cli_nothing_to_move() {
    let root = tempfile::tempdir().unwrap();
    let (old, new) = (root.path().join("prio-cli"), root.path().join("velvet-cli"));
    assert_eq!(
        migrate_from_prio(&old, &new).unwrap(),
        MigrateOutcome::NothingToMove
    );
    assert!(!new.exists());
}
