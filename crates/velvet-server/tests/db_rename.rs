//! The move of `prio-server.sqlite3` (and its `-wal` and `-shm`) to the
//! Velvet name.

use std::fs;
use std::path::Path;

use uuid::Uuid;
use velvet_server::DB_FILE;
use velvet_server::accounts::db::{Db, rename_legacy_db};

const OLD: &str = "prio-server.sqlite3";

#[tokio::test]
async fn server_renames_db_and_wal() {
    let src = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let client_id = Uuid::new_v4();

    // Write an account in WAL mode and copy the files while the database is
    // still open, so the account sits in the WAL, not in the main file.
    let db = Db::open(&src.path().join(OLD)).unwrap();
    db.create_account("a@example.com", "hash", client_id, 1_000)
        .await
        .unwrap();
    let wal = src.path().join(format!("{OLD}-wal"));
    assert!(
        fs::metadata(&wal).unwrap().len() > 0,
        "the account is in the WAL"
    );
    fs::copy(src.path().join(OLD), dir.path().join(OLD)).unwrap();
    fs::copy(&wal, dir.path().join(format!("{OLD}-wal"))).unwrap();
    fs::write(dir.path().join(format!("{OLD}-shm")), b"").unwrap();
    drop(db);

    assert!(rename_legacy_db(dir.path()).unwrap());
    for suffix in ["", "-wal", "-shm"] {
        assert!(
            dir.path().join(format!("{DB_FILE}{suffix}")).exists(),
            "{suffix}"
        );
        assert!(
            !dir.path().join(format!("{OLD}{suffix}")).exists(),
            "{suffix}"
        );
    }
    let db = Db::open(&dir.path().join(DB_FILE)).unwrap();
    let account = db.account_by_email("a@example.com").await.unwrap();
    assert_eq!(account.unwrap().client_id, client_id);
}

#[test]
fn server_leaves_new_db_alone() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(OLD), b"old").unwrap();
    fs::write(dir.path().join(DB_FILE), b"new").unwrap();
    assert!(!rename_legacy_db(dir.path()).unwrap());
    assert_eq!(read(&dir.path().join(OLD)), "old");
    assert_eq!(read(&dir.path().join(DB_FILE)), "new");
}

#[test]
fn server_without_any_db_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!rename_legacy_db(dir.path()).unwrap());
    assert!(!dir.path().join(DB_FILE).exists());
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}
