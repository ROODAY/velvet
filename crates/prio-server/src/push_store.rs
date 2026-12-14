//! Push registrations, in prio-server's own SQLite database (the `registrations`
//! table of [`Db`]'s schema, on its connection).
//!
//! One row per session (the session is the device), under its account.
//! Revoking the session deletes the row (`ON DELETE CASCADE`). `updated_at`
//! (unix milliseconds) drives the 30-day expiry; `seq` orders rows by last
//! registration for the per-account device cap.

use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, params};

use crate::accounts::db::Db;

/// One registered session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub session_id: i64,
    pub transport: String,
    pub endpoint: String,
    /// The subscription's public key (65 bytes) and auth secret (16 bytes).
    pub p256dh: Vec<u8>,
    pub auth: Vec<u8>,
    /// Unix milliseconds of the last registration.
    pub updated_at: i64,
}

/// Where and how to push one session: its endpoint and keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) session_id: i64,
    pub(crate) endpoint: String,
    pub(crate) p256dh: Vec<u8>,
    pub(crate) auth: Vec<u8>,
}

impl From<Registration> for Target {
    fn from(r: Registration) -> Target {
        Target {
            session_id: r.session_id,
            endpoint: r.endpoint,
            p256dh: r.p256dh,
            auth: r.auth,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Store {
    conn: Arc<Mutex<Connection>>,
}

pub(crate) type Result<T> = std::result::Result<T, StoreError>;

#[derive(Debug)]
pub(crate) struct StoreError(String);

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError(e.to_string())
    }
}

impl Store {
    /// The push store on `db`'s connection.
    pub(crate) fn new(db: &Db) -> Store {
        Store {
            conn: db.conn.clone(),
        }
    }

    /// Runs `f` on the connection off the async runtime.
    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = conn.lock().unwrap_or_else(|p| p.into_inner());
            f(&mut conn)
        })
        .await
        .map_err(|e| StoreError(e.to_string()))?
    }

    /// Inserts or refreshes the session's registration, then drops the
    /// account's oldest registrations beyond `max_devices`. Returns how many
    /// were dropped.
    pub(crate) async fn upsert(
        &self,
        account_id: i64,
        reg: Registration,
        max_devices: usize,
    ) -> Result<usize> {
        self.run(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO registrations
                     (account_id, session_id, transport, endpoint, p256dh, auth, updated_at, seq)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, (SELECT COALESCE(MAX(seq), 0) + 1 FROM registrations))
                 ON CONFLICT (account_id, session_id) DO UPDATE SET
                     transport = excluded.transport,
                     endpoint = excluded.endpoint,
                     p256dh = excluded.p256dh,
                     auth = excluded.auth,
                     updated_at = excluded.updated_at,
                     seq = excluded.seq",
                params![
                    account_id,
                    reg.session_id,
                    reg.transport,
                    reg.endpoint,
                    reg.p256dh,
                    reg.auth,
                    reg.updated_at
                ],
            )?;
            let dropped = tx.execute(
                "DELETE FROM registrations WHERE account_id = ?1 AND seq NOT IN (
                     SELECT seq FROM registrations WHERE account_id = ?1
                     ORDER BY seq DESC LIMIT ?2)",
                params![account_id, max_devices as i64],
            )?;
            tx.commit()?;
            Ok(dropped)
        })
        .await
    }

    /// Removes the session's registration. Returns whether one existed.
    pub(crate) async fn remove(&self, session_id: i64) -> Result<bool> {
        self.run(move |conn| {
            let n = conn.execute(
                "DELETE FROM registrations WHERE session_id = ?1",
                [session_id],
            )?;
            Ok(n > 0)
        })
        .await
    }

    /// Removes the session's registration only if it still has `endpoint`,
    /// so a dead endpoint can't take a fresh re-registration with it.
    pub(crate) async fn remove_endpoint(&self, session_id: i64, endpoint: String) -> Result<bool> {
        self.run(move |conn| {
            let n = conn.execute(
                "DELETE FROM registrations WHERE session_id = ?1 AND endpoint = ?2",
                params![session_id, endpoint],
            )?;
            Ok(n > 0)
        })
        .await
    }

    /// The account's registrations updated at or after `since`, oldest first.
    pub(crate) async fn list(&self, account_id: i64, since: i64) -> Result<Vec<Registration>> {
        self.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT session_id, transport, endpoint, p256dh, auth, updated_at FROM registrations
                 WHERE account_id = ?1 AND updated_at >= ?2 ORDER BY seq",
            )?;
            let rows = stmt.query_map(params![account_id, since], |r| {
                Ok(Registration {
                    session_id: r.get(0)?,
                    transport: r.get(1)?,
                    endpoint: r.get(2)?,
                    p256dh: r.get(3)?,
                    auth: r.get(4)?,
                    updated_at: r.get(5)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    /// The session's push target, if it's registered and updated at or
    /// after `since`.
    pub(crate) async fn target(&self, session_id: i64, since: i64) -> Result<Option<Target>> {
        self.run(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT endpoint, p256dh, auth FROM registrations
                     WHERE session_id = ?1 AND updated_at >= ?2",
                    params![session_id, since],
                    |r| {
                        Ok(Target {
                            session_id,
                            endpoint: r.get(0)?,
                            p256dh: r.get(1)?,
                            auth: r.get(2)?,
                        })
                    },
                )
                .optional()?)
        })
        .await
    }

    /// The push targets of `sessions` that are registered and updated at or
    /// after `since`, oldest registration first.
    #[allow(dead_code)] // the live channel's pushes use it (a later task)
    pub(crate) async fn targets_of(&self, sessions: &[i64], since: i64) -> Result<Vec<Target>> {
        let sessions = sessions.to_vec();
        self.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT endpoint, p256dh, auth FROM registrations
                 WHERE session_id = ?1 AND updated_at >= ?2",
            )?;
            let mut found = Vec::new();
            for session_id in sessions {
                let row = stmt
                    .query_row(params![session_id, since], |r| {
                        Ok(Target {
                            session_id,
                            endpoint: r.get(0)?,
                            p256dh: r.get(1)?,
                            auth: r.get(2)?,
                        })
                    })
                    .optional()?;
                found.extend(row);
            }
            Ok(found)
        })
        .await
    }

    /// Deletes registrations updated before `before`. Returns how many.
    pub(crate) async fn expire(&self, before: i64) -> Result<usize> {
        self.run(move |conn| {
            Ok(conn.execute(
                "DELETE FROM registrations WHERE updated_at < ?1",
                params![before],
            )?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::db::{Account, SessionKind};
    use crate::accounts::scopes::Scopes;
    use uuid::Uuid;

    /// A store with two accounts (ids 1 and 2), sessions made on demand.
    struct Fixture {
        db: Db,
        store: Store,
    }

    async fn fixture() -> Fixture {
        let db = Db::in_memory().unwrap();
        for n in 1..=2u128 {
            let email = format!("user{n}@example.com");
            let _: Account = db
                .create_account(&email, "x", Uuid::from_u128(n), 0)
                .await
                .unwrap();
        }
        let store = Store::new(&db);
        Fixture { db, store }
    }

    impl Fixture {
        async fn session(&self, account_id: i64) -> i64 {
            let (s, _) = self
                .db
                .create_session(account_id, SessionKind::Device, "d", Scopes::ALL, None, 0)
                .await
                .unwrap();
            s.id
        }
    }

    fn reg(session_id: i64, endpoint: &str, at: i64) -> Registration {
        Registration {
            session_id,
            transport: "unifiedpush".into(),
            endpoint: endpoint.into(),
            p256dh: vec![4; 65],
            auth: vec![9; 16],
            updated_at: at,
        }
    }

    #[tokio::test]
    async fn upsert_replaces_the_row() {
        let f = fixture().await;
        let s = &f.store;
        let d = f.session(1).await;
        s.upsert(1, reg(d, "https://a.example/1", 10), 20)
            .await
            .unwrap();
        s.upsert(1, reg(d, "https://a.example/2", 20), 20)
            .await
            .unwrap();
        let rows = s.list(1, 0).await.unwrap();
        assert_eq!(rows, vec![reg(d, "https://a.example/2", 20)]);
        // Other accounts don't see it.
        assert!(s.list(2, 0).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn cap_drops_the_least_recently_registered() {
        let f = fixture().await;
        let s = &f.store;
        let mut ids = vec![];
        for _ in 0..4 {
            ids.push(f.session(1).await);
        }
        for &d in &ids[..3] {
            s.upsert(1, reg(d, "https://a.example/x", 5), 3)
                .await
                .unwrap();
        }
        // Refreshing the first makes the second the oldest.
        s.upsert(1, reg(ids[0], "https://a.example/x", 5), 3)
            .await
            .unwrap();
        let dropped = s
            .upsert(1, reg(ids[3], "https://a.example/x", 5), 3)
            .await
            .unwrap();
        assert_eq!(dropped, 1);
        let sessions: Vec<i64> = s
            .list(1, 0)
            .await
            .unwrap()
            .iter()
            .map(|r| r.session_id)
            .collect();
        assert_eq!(sessions, vec![ids[2], ids[0], ids[3]]);
        // The cap is per account.
        let other = f.session(2).await;
        s.upsert(2, reg(other, "https://a.example/x", 5), 3)
            .await
            .unwrap();
        assert_eq!(s.list(1, 0).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn expiry_and_since() {
        let f = fixture().await;
        let s = &f.store;
        let (old, new) = (f.session(1).await, f.session(1).await);
        s.upsert(1, reg(old, "https://a.example/old", 100), 20)
            .await
            .unwrap();
        s.upsert(1, reg(new, "https://a.example/new", 200), 20)
            .await
            .unwrap();
        assert_eq!(s.list(1, 150).await.unwrap().len(), 1);
        assert_eq!(s.target(old, 150).await.unwrap(), None);
        assert_eq!(s.expire(150).await.unwrap(), 1);
        let target = s.target(new, 0).await.unwrap().unwrap();
        assert_eq!(target.endpoint, "https://a.example/new");
        assert_eq!((target.p256dh, target.auth), (vec![4; 65], vec![9; 16]));
        let both = s.targets_of(&[new, old, 999], 0).await.unwrap();
        assert_eq!(both.len(), 1);
        assert_eq!(both[0].session_id, new);
    }

    #[tokio::test]
    async fn remove_endpoint_checks_the_endpoint() {
        let f = fixture().await;
        let s = &f.store;
        let d = f.session(1).await;
        s.upsert(1, reg(d, "https://a.example/new", 1), 20)
            .await
            .unwrap();
        assert!(
            !s.remove_endpoint(d, "https://a.example/old".into())
                .await
                .unwrap()
        );
        assert!(
            s.remove_endpoint(d, "https://a.example/new".into())
                .await
                .unwrap()
        );
        assert!(!s.remove(d).await.unwrap());
    }

    #[tokio::test]
    async fn revoking_the_session_or_deleting_the_account_drops_it() {
        let f = fixture().await;
        let s = &f.store;
        let (a, b) = (f.session(1).await, f.session(1).await);
        for d in [a, b] {
            s.upsert(1, reg(d, "https://a.example/x", 1), 20)
                .await
                .unwrap();
        }
        assert!(f.db.revoke_session(a).await.unwrap());
        assert_eq!(
            s.list(1, 0).await.unwrap(),
            vec![reg(b, "https://a.example/x", 1)]
        );
        assert!(f.db.delete_account(1).await.unwrap());
        assert!(s.list(1, 0).await.unwrap().is_empty());
        // A revoked session can't register.
        assert!(
            s.upsert(2, reg(a, "https://a.example/x", 1), 20)
                .await
                .is_err()
        );
    }
}
