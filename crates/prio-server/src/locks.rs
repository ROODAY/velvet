//! Per-client-id write locks: orders sync writes against key rotation,
//! purges and account deletion, one client id at a time.
//!
//! A sync write holds its client id's lock shared ([`ClientLocks::write_for`])
//! from its re-check until it is written. Rotation, purge and delete hold the
//! ids they change exclusively ([`ClientLocks::exclusive`]), so no write that
//! passed the gate earlier lands on an id after it was blocked or purged,
//! while writes to other clients carry on.
//!
//! Lock order, everywhere: the sync write budget first, then client locks.
//! Exclusive callers never take the budget, and take several ids in sorted
//! order, so two of them can't deadlock.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};
use uuid::Uuid;

/// Dead entries are swept out when the map grows past this many.
const PRUNE_AT: usize = 64;

#[derive(Default)]
struct Inner {
    locks: HashMap<Uuid, Weak<RwLock<()>>>,
    prune_at: usize,
}

/// A lock per client id, created on demand and dropped once no guard holds it.
#[derive(Default)]
pub(crate) struct ClientLocks {
    inner: Mutex<Inner>,
}

impl ClientLocks {
    fn lock_for(&self, client: Uuid) -> Arc<RwLock<()>> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lock) = inner.locks.get(&client).and_then(Weak::upgrade) {
            return lock;
        }
        if inner.locks.len() >= inner.prune_at.max(PRUNE_AT) {
            inner.locks.retain(|_, w| w.strong_count() > 0);
            inner.prune_at = inner.locks.len() * 2;
        }
        let lock = Arc::new(RwLock::new(()));
        inner.locks.insert(client, Arc::downgrade(&lock));
        lock
    }

    /// A sync write for `client`: shared on its id, so writes to it (and to
    /// every other id) run together, but not during an [`exclusive`] section
    /// on it.
    ///
    /// [`exclusive`]: ClientLocks::exclusive
    pub(crate) async fn write_for(&self, client: Uuid) -> OwnedRwLockReadGuard<()> {
        self.lock_for(client).read_owned().await
    }

    /// Rotation, purge and delete: exclusive on each of `clients`, taken in
    /// sorted order (duplicates once).
    pub(crate) async fn exclusive(&self, clients: &[Uuid]) -> Vec<OwnedRwLockWriteGuard<()>> {
        let mut ids = clients.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut guards = Vec::with_capacity(ids.len());
        for id in ids {
            guards.push(self.lock_for(id).write_owned().await);
        }
        guards
    }

    /// How many ids have an entry (live or not yet swept), for tests.
    #[cfg(test)]
    fn entries(&self) -> usize {
        self.inner.lock().unwrap().locks.len()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    const SHORT: Duration = Duration::from_millis(100);
    const LONG: Duration = Duration::from_secs(5);

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[tokio::test]
    async fn writes_to_different_clients_run_during_a_purge() {
        let locks = Arc::new(ClientLocks::default());
        let (a, b) = (id(1), id(2));
        let held = locks.exclusive(&[a]).await;
        // Another client is not held up.
        timeout(LONG, locks.write_for(b))
            .await
            .expect("a write to another client waited");
        // The same client waits until the exclusive guard drops.
        assert!(timeout(SHORT, locks.write_for(a)).await.is_err());
        let waiting = tokio::spawn({
            let locks = locks.clone();
            async move { locks.write_for(a).await }
        });
        tokio::time::sleep(SHORT).await;
        assert!(!waiting.is_finished());
        drop(held);
        timeout(LONG, waiting).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn exclusive_on_two_ids_never_deadlocks() {
        let locks = Arc::new(ClientLocks::default());
        let (a, b) = (id(1), id(2));
        for _ in 0..50 {
            let one = tokio::spawn({
                let locks = locks.clone();
                async move {
                    let _g = locks.exclusive(&[a, b]).await;
                    tokio::task::yield_now().await;
                }
            });
            let two = tokio::spawn({
                let locks = locks.clone();
                async move {
                    let _g = locks.exclusive(&[b, a, b]).await;
                    tokio::task::yield_now().await;
                }
            });
            timeout(LONG, async {
                one.await.unwrap();
                two.await.unwrap();
            })
            .await
            .expect("deadlocked");
        }
    }

    #[tokio::test]
    async fn entries_go_when_no_guard_holds_them() {
        let locks = ClientLocks::default();
        for n in 0..(PRUNE_AT as u128 * 3) {
            drop(locks.write_for(id(n)).await);
        }
        assert!(locks.entries() <= PRUNE_AT + 1, "{}", locks.entries());
        // A held one survives a prune.
        let held = locks.exclusive(&[id(1000)]).await;
        for n in 0..(PRUNE_AT as u128 * 3) {
            drop(locks.write_for(id(n)).await);
        }
        assert!(timeout(SHORT, locks.write_for(id(1000))).await.is_err());
        drop(held);
    }
}
