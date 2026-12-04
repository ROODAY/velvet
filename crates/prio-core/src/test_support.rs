//! Helpers shared by tests.

/// URL of the sync server used by sync tests, read from `PRIO_SYNC_URL`.
///
/// Returns `None` (after an `eprintln!`) when the variable is unset locally,
/// so the test can skip. Panics if `CI` is set and the variable is missing.
pub fn sync_url() -> Option<String> {
    match std::env::var("PRIO_SYNC_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            if std::env::var_os("CI").is_some() {
                panic!("PRIO_SYNC_URL must be set when CI is set");
            }
            eprintln!("PRIO_SYNC_URL not set; skipping sync-server test");
            None
        }
    }
}

/// A store over fresh in-memory storage, for tests.
pub async fn mem_store(
    tz: chrono_tz::Tz,
) -> crate::store::Store<taskchampion::storage::inmemory::InMemoryStorage> {
    crate::store::Store::open(taskchampion::storage::inmemory::InMemoryStorage::new(), tz)
        .await
        .expect("open in-memory store")
}

/// A "today" far in the future, so no repeat successor is hidden.
pub fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2100, 1, 1).expect("valid date")
}
