//! Push registrations, in prio-server's own SQLite database.
//!
//! One row per `(client id, device)`. `updated_at` (unix milliseconds) drives
//! the 30-day expiry; `seq` orders rows by last registration for the device cap.

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// One registered device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub device: Uuid,
    pub transport: String,
    pub endpoint: String,
    /// Unix milliseconds of the last registration.
    pub updated_at: i64,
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
    pub(crate) fn open(path: &Path) -> Result<Store> {
        Store::init(Connection::open(path)?)
    }

    #[cfg(test)]
    fn in_memory() -> Result<Store> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS registrations (
                 client_id  TEXT NOT NULL,
                 device     TEXT NOT NULL,
                 transport  TEXT NOT NULL,
                 endpoint   TEXT NOT NULL,
                 updated_at INTEGER NOT NULL,
                 seq        INTEGER NOT NULL,
                 PRIMARY KEY (client_id, device)
             );",
        )?;
        Ok(Store {
            conn: Arc::new(Mutex::new(conn)),
        })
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

    /// Inserts or refreshes a registration, then drops the client's oldest
    /// registrations beyond `max_devices`. Returns how many were dropped.
    pub(crate) async fn upsert(
        &self,
        client: Uuid,
        reg: Registration,
        max_devices: usize,
    ) -> Result<usize> {
        self.run(move |conn| {
            let tx = conn.transaction()?;
            let client = client.to_string();
            tx.execute(
                "INSERT INTO registrations (client_id, device, transport, endpoint, updated_at, seq)
                 VALUES (?1, ?2, ?3, ?4, ?5, (SELECT COALESCE(MAX(seq), 0) + 1 FROM registrations))
                 ON CONFLICT (client_id, device) DO UPDATE SET
                     transport = excluded.transport,
                     endpoint = excluded.endpoint,
                     updated_at = excluded.updated_at,
                     seq = excluded.seq",
                params![
                    client,
                    reg.device.to_string(),
                    reg.transport,
                    reg.endpoint,
                    reg.updated_at
                ],
            )?;
            let dropped = tx.execute(
                "DELETE FROM registrations WHERE client_id = ?1 AND seq NOT IN (
                     SELECT seq FROM registrations WHERE client_id = ?1
                     ORDER BY seq DESC LIMIT ?2)",
                params![client, max_devices as i64],
            )?;
            tx.commit()?;
            Ok(dropped)
        })
        .await
    }

    /// Removes a registration. Returns whether one existed.
    pub(crate) async fn remove(&self, client: Uuid, device: Uuid) -> Result<bool> {
        self.run(move |conn| {
            let n = conn.execute(
                "DELETE FROM registrations WHERE client_id = ?1 AND device = ?2",
                params![client.to_string(), device.to_string()],
            )?;
            Ok(n > 0)
        })
        .await
    }

    /// Removes a registration only if it still has `endpoint`, so a dead
    /// endpoint can't take a fresh re-registration with it.
    pub(crate) async fn remove_endpoint(
        &self,
        client: Uuid,
        device: Uuid,
        endpoint: String,
    ) -> Result<bool> {
        self.run(move |conn| {
            let n = conn.execute(
                "DELETE FROM registrations WHERE client_id = ?1 AND device = ?2 AND endpoint = ?3",
                params![client.to_string(), device.to_string(), endpoint],
            )?;
            Ok(n > 0)
        })
        .await
    }

    /// The client's registrations updated at or after `since`, oldest first.
    pub(crate) async fn list(&self, client: Uuid, since: i64) -> Result<Vec<Registration>> {
        self.run(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT device, transport, endpoint, updated_at FROM registrations
                 WHERE client_id = ?1 AND updated_at >= ?2 ORDER BY seq",
            )?;
            let rows = stmt.query_map(params![client.to_string(), since], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (device, transport, endpoint, updated_at) = row?;
                // Rows are only written with valid UUIDs; skip anything else.
                if let Ok(device) = Uuid::parse_str(&device) {
                    out.push(Registration {
                        device,
                        transport,
                        endpoint,
                        updated_at,
                    });
                }
            }
            Ok(out)
        })
        .await
    }

    /// The device's endpoint, if it's registered and updated at or after `since`.
    pub(crate) async fn endpoint(
        &self,
        client: Uuid,
        device: Uuid,
        since: i64,
    ) -> Result<Option<String>> {
        self.run(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT endpoint FROM registrations
                     WHERE client_id = ?1 AND device = ?2 AND updated_at >= ?3",
                    params![client.to_string(), device.to_string(), since],
                    |r| r.get(0),
                )
                .optional()?)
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

    fn reg(device: u128, endpoint: &str, at: i64) -> Registration {
        Registration {
            device: Uuid::from_u128(device),
            transport: "unifiedpush".into(),
            endpoint: endpoint.into(),
            updated_at: at,
        }
    }

    #[tokio::test]
    async fn upsert_replaces_the_row() {
        let s = Store::in_memory().unwrap();
        let c = Uuid::from_u128(1);
        s.upsert(c, reg(1, "https://a.example/1", 10), 20)
            .await
            .unwrap();
        s.upsert(c, reg(1, "https://a.example/2", 20), 20)
            .await
            .unwrap();
        let rows = s.list(c, 0).await.unwrap();
        assert_eq!(rows, vec![reg(1, "https://a.example/2", 20)]);
        // Other clients don't see it.
        assert!(s.list(Uuid::from_u128(2), 0).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn cap_drops_the_least_recently_registered() {
        let s = Store::in_memory().unwrap();
        let c = Uuid::from_u128(1);
        for d in 1..=3 {
            s.upsert(c, reg(d, "https://a.example/x", 5), 3)
                .await
                .unwrap();
        }
        // Refreshing device 1 makes device 2 the oldest.
        s.upsert(c, reg(1, "https://a.example/x", 5), 3)
            .await
            .unwrap();
        let dropped = s
            .upsert(c, reg(4, "https://a.example/x", 5), 3)
            .await
            .unwrap();
        assert_eq!(dropped, 1);
        let devices: Vec<u128> = s
            .list(c, 0)
            .await
            .unwrap()
            .iter()
            .map(|r| r.device.as_u128())
            .collect();
        assert_eq!(devices, vec![3, 1, 4]);
        // The cap is per client.
        s.upsert(Uuid::from_u128(2), reg(9, "https://a.example/x", 5), 3)
            .await
            .unwrap();
        assert_eq!(s.list(c, 0).await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn expiry_and_since() {
        let s = Store::in_memory().unwrap();
        let c = Uuid::from_u128(1);
        s.upsert(c, reg(1, "https://a.example/old", 100), 20)
            .await
            .unwrap();
        s.upsert(c, reg(2, "https://a.example/new", 200), 20)
            .await
            .unwrap();
        assert_eq!(s.list(c, 150).await.unwrap().len(), 1);
        assert_eq!(s.endpoint(c, Uuid::from_u128(1), 150).await.unwrap(), None);
        assert_eq!(s.expire(150).await.unwrap(), 1);
        assert_eq!(
            s.endpoint(c, Uuid::from_u128(2), 0)
                .await
                .unwrap()
                .as_deref(),
            Some("https://a.example/new")
        );
    }

    #[tokio::test]
    async fn remove_endpoint_checks_the_endpoint() {
        let s = Store::in_memory().unwrap();
        let c = Uuid::from_u128(1);
        let d = Uuid::from_u128(1);
        s.upsert(c, reg(1, "https://a.example/new", 1), 20)
            .await
            .unwrap();
        assert!(
            !s.remove_endpoint(c, d, "https://a.example/old".into())
                .await
                .unwrap()
        );
        assert!(
            s.remove_endpoint(c, d, "https://a.example/new".into())
                .await
                .unwrap()
        );
        assert!(!s.remove(c, d).await.unwrap());
    }
}
