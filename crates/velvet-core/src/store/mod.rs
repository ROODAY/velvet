//! The write side: commands become TaskChampion operations, and the in-memory
//! index is refreshed after every commit.

pub(crate) mod journal;
mod lists;
#[cfg(test)]
mod restore_tests;
mod tags;
pub(crate) mod tap;
mod tasks;
mod undo;

use crate::error::{Result, VelvetError};
use crate::index::Index;
use crate::join::{RemoteSummary, probe_remote_on};
use crate::keys::{
    ACCOUNTS, META_UUID, MODIFIED, SCHEMA_VERSION, STATUS, decode_ts, encode_ts, legacy,
};
use crate::model::MetaRecord;
use crate::record::{Record, force_meta_fields, parse_record, write_meta_fields};
use crate::restore;
use crate::sync::{Connection, SyncConfig, SyncOutcome, map_sync_error};
use chrono_tz::Tz;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tap::Tap;
use taskchampion::server::Server;
use taskchampion::storage::Storage;
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Operation, Operations, Replica, TaskData};
use uuid::Uuid;

/// Above this many records, [`Store::stamp_modified`] reads them all at once.
const STAMP_ONE_BY_ONE: usize = 8;

/// TaskChampion sends this many bytes of operations in one version.
const SENT_AT_ONCE: usize = 1_000_000;

/// How often [`Store::sync`] combines with a server that changes meanwhile.
const COMBINE_AT_MOST: usize = 5;

/// How many versions [`Store::read_earlier`] reads before they are saved.
const SAVE_EARLIER_AT: usize = 100;

/// What [`Store::combine`] came to.
enum Combined {
    /// With so many tasks and lists for the server; and whether it didn't know
    /// this replica's version.
    Done(usize, bool),
    /// Another process changed this replica meanwhile: nothing was done.
    Changed,
    /// The server doesn't know this replica's version.
    NotOurs,
}

pub struct Store<S: Storage> {
    replica: Replica<Tap<S>>,
    /// Shared with the replica's storage (see [`tap`]).
    want: tap::Shared,
    seen: Arc<tap::Seen>,
    index: Arc<Index>,
    tz: Tz,
    /// The data is from a newer Velvet (schema above [`SCHEMA_VERSION`]):
    /// reads work, every write and sync is refused with `UpdateRequired`.
    newer: bool,
    /// Why the last migration pass after a sync failed, if it did.
    migration_error: Option<String>,
    /// The stored data may still need migrating: it was opened without that,
    /// or the last pass failed.
    migrate_due: bool,
    /// Whether a sync leaves its connection for the next one. Only in a
    /// browser, which looks after its own sockets: anywhere else a sync after
    /// a network outage could wait 30 s on one that is dead, and TaskChampion
    /// has no setting for it.
    keep_connection: bool,
    /// The connection of the last sync, if that went through.
    connection: Option<Connection>,
    history: undo::History,
    /// Where the syncs of this replica are noted (see [`journal`]).
    journal: journal::Slot,
    /// The version the last sync noted ends with, once the journal was looked
    /// at for what is missing in it, and that ([`Store::read_earlier`]).
    noted_to: Option<Uuid>,
    gap: Option<(Uuid, Uuid)>,
    /// There are old deleted tasks to blank after the next sync.
    blank_due: bool,
    /// Added to the clock; zero but in tests.
    clock_offset: chrono::Duration,
}

impl<S: Storage> Store<S> {
    /// Opens the store: blanks tasks deleted long ago, brings the data to the
    /// current schema (creating the settings record, migrating schema 2 data)
    /// and builds the index. Data from a newer Velvet is `UpdateRequired`.
    pub async fn open(storage: S, tz: Tz) -> Result<Store<S>> {
        Self::open_with(storage, tz, true, false).await
    }

    /// Like [`Store::open`], but data from a newer Velvet opens read-only:
    /// the store works as a reader, and every write and sync fails with
    /// `UpdateRequired`. The engine opens this way so the user still sees
    /// their tasks.
    pub(crate) async fn open_readable(storage: S, tz: Tz) -> Result<Store<S>> {
        Self::open_with(storage, tz, true, true).await
    }

    /// Like [`Store::open_readable`] but without creating the settings record
    /// (or migrating), so a fresh store holds no operations at all and a sync
    /// of it uploads nothing.
    pub(crate) async fn open_bare(storage: S, tz: Tz) -> Result<Store<S>> {
        Self::open_with(storage, tz, false, true).await
    }

    async fn open_with(
        storage: S,
        tz: Tz,
        with_meta: bool,
        tolerate_newer: bool,
    ) -> Result<Store<S>> {
        let (storage, want, seen) = Tap::new(storage);
        let replica = Replica::new(storage);
        let mut store = Store {
            replica,
            want,
            seen,
            index: Arc::new(Index::from_records([], tz)),
            tz,
            newer: false,
            migration_error: None,
            migrate_due: !with_meta,
            keep_connection: cfg!(target_arch = "wasm32"),
            connection: None,
            history: undo::History::new(),
            journal: journal::Slot::Memory,
            noted_to: None,
            gap: None,
            blank_due: false,
            clock_offset: chrono::Duration::zero(),
        };
        // Checked before anything is written.
        let all = store.all_data().await?;
        let stored = all.get(&META_UUID).and_then(|d| schema_of(d, tz));
        if stored.is_some_and(|v| v > SCHEMA_VERSION) {
            if !tolerate_newer {
                return Err(VelvetError::UpdateRequired);
            }
            // Read-only: nothing is blanked, set up or migrated.
            store.index_from(all);
            return Ok(store);
        }
        let current = stored == Some(SCHEMA_VERSION) && !holds_legacy(&all);
        let mut blank = blank_old_deleted(&all, store.now());
        if !blank.is_empty() && !store.unsynced_and_base().await?.1.is_nil() {
            // Another device may have brought one back.
            store.blank_due = true;
            blank.clear();
        }
        if (current || !with_meta) && blank.is_empty() {
            // Nothing to write, so what was read is what is stored.
            store.index_from(all);
            return Ok(store);
        }
        if !blank.is_empty() {
            // As after a migration: an undo must not reach it.
            blank.push(Operation::UndoPoint);
            store.replica.commit_operations(blank).await?;
        }
        if with_meta {
            store.ensure_schema().await?;
        }
        store.refresh().await?;
        Ok(store)
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    /// The current index as a shared snapshot: publishing it is an `Arc` clone.
    pub fn index_arc(&self) -> Arc<Index> {
        self.index.clone()
    }

    /// Switches the time zone and rebuilds the index (dates and "today"
    /// depend on it). Does nothing when the zone is unchanged.
    pub async fn set_tz(&mut self, tz: Tz) -> Result<()> {
        if tz == self.tz {
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.tz, tz);
        let rebuilt = self.refresh().await;
        if rebuilt.is_err() {
            // Keep the zone and the index in agreement.
            self.tz = previous;
        }
        rebuilt
    }

    /// Today's date in the store's time zone.
    pub(crate) fn today(&self) -> chrono::NaiveDate {
        self.now().with_timezone(&self.tz).date_naive()
    }

    #[doc(hidden)]
    pub fn now(&self) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc::now() + self.clock_offset
    }

    /// For tests: this device's clock runs ahead by `offset`, or behind. What
    /// it changes is stamped with that time too, as a sync compares it.
    #[doc(hidden)]
    pub fn set_clock_offset(&mut self, offset: chrono::Duration) {
        self.clock_offset = offset;
    }

    /// What `cfg`'s account holds on its server. The connection is left for
    /// the sync that follows, so that the key is derived once.
    pub(crate) async fn probe_remote(&mut self, cfg: &SyncConfig) -> Result<RemoteSummary> {
        let mut connection = match self.connection.take() {
            Some(c) if c.is_for(cfg) => c,
            _ => Connection::open(cfg).await?,
        };
        let remote = probe_remote_on(connection.start_sync()).await?;
        self.connection = Some(connection);
        Ok(remote)
    }

    /// Lets go of a connection [`Store::probe_remote`] left, where none is
    /// kept between syncs.
    pub(crate) fn release_connection(&mut self) {
        if self.gap.is_some() {
            // Dropped once that is read.
            return;
        }
        if !self.keep_connection {
            self.connection = None;
        }
    }

    pub(crate) fn take_connection(&mut self) -> Option<Connection> {
        self.connection.take()
    }

    pub(crate) fn hand_connection(&mut self, connection: Option<Connection>) {
        self.connection = connection;
    }

    /// Whether the settings are the only record here.
    pub(crate) async fn holds_only_settings(&mut self) -> Result<bool> {
        Ok(self.own_records(&HashSet::new()).await?.is_empty())
    }

    /// Syncs with the server. A failed sync leaves local data intact; the index
    /// always reflects whatever was applied.
    pub async fn sync(&mut self, cfg: &SyncConfig) -> Result<SyncOutcome> {
        self.sync_as(cfg, false).await
    }

    /// [`Store::sync`] with the account this device last synced with. When its
    /// server lost what they had synced, the two are combined
    /// ([`crate::restore`]). Never for another account: that is a join.
    pub async fn sync_own(&mut self, cfg: &SyncConfig) -> Result<SyncOutcome> {
        self.sync_as(cfg, true).await
    }

    async fn sync_as(&mut self, cfg: &SyncConfig, own: bool) -> Result<SyncOutcome> {
        self.ensure_writable()?;
        let mut connection = match self.connection.take() {
            Some(c) if c.is_for(cfg) => c,
            _ => Connection::open(cfg).await?,
        };
        self.syncs_with(Some(cfg.client_id));
        let out = self
            .sync_through(connection.start_sync(), cfg.avoid_snapshots, own)
            .await;
        if out.is_ok() && (self.keep_connection || self.gap.is_some()) {
            self.connection = Some(connection);
        }
        out
    }

    fn syncs_with(&self, account: Option<Uuid>) {
        *self.seen.account.lock().unwrap_or_else(|e| e.into_inner()) = account;
    }

    /// [`Store::sync`] for a device that never synced: the account's data takes
    /// the place of its settings, which are never sent. `None`, with nothing
    /// changed, when it holds anything else.
    pub(crate) async fn sync_in_place_of_settings(
        &mut self,
        cfg: &SyncConfig,
    ) -> Result<Option<SyncOutcome>> {
        self.seen.holds_more.store(false, Ordering::Relaxed);
        self.seen.drops_settings.store(true, Ordering::Relaxed);
        let out = self.sync(cfg).await;
        self.seen.drops_settings.store(false, Ordering::Relaxed);
        if self.seen.holds_more.swap(false, Ordering::Relaxed) {
            return Ok(None);
        }
        let out = out?;
        // What was undoable here is gone.
        self.history = undo::History::new();
        Ok(Some(out))
    }

    /// [`Store::sync`], plus the first version this sync uploaded with the
    /// nil parent, if the server accepted one (even when the sync then
    /// failed).
    pub(crate) async fn sync_recording(
        &mut self,
        cfg: &SyncConfig,
    ) -> (Result<SyncOutcome>, Option<Uuid>) {
        if let Err(e) = self.ensure_writable() {
            return (Err(e), None);
        }
        self.connection = None;
        let mut connection = match Connection::open(cfg).await {
            Ok(c) => c,
            Err(e) => return (Err(e), None),
        };
        self.syncs_with(Some(cfg.client_id));
        let out = self
            .sync_with(connection.start_sync(), cfg.avoid_snapshots)
            .await;
        (out, connection.first_upload())
    }

    pub(crate) async fn sync_with(
        &mut self,
        server: &mut Box<dyn Server>,
        avoid_snapshots: bool,
    ) -> Result<SyncOutcome> {
        self.sync_through(server, avoid_snapshots, false).await
    }

    #[cfg(test)]
    pub(crate) async fn sync_own_with(
        &mut self,
        server: &mut Box<dyn Server>,
        avoid_snapshots: bool,
    ) -> Result<SyncOutcome> {
        self.sync_through(server, avoid_snapshots, true).await
    }

    /// [`Store::combine_or_sync`], and what is left to do after a sync.
    async fn sync_through(
        &mut self,
        server: &mut Box<dyn Server>,
        avoid_snapshots: bool,
        own: bool,
    ) -> Result<SyncOutcome> {
        let mut out = self.combine_or_sync(server, avoid_snapshots, own).await?;
        if std::mem::take(&mut self.blank_due) {
            let mut blank = blank_old_deleted(&self.all_data().await?, self.now());
            if !blank.is_empty() {
                blank.push(Operation::UndoPoint);
                self.replica.commit_operations(blank).await?;
                self.history = undo::History::new();
                self.refresh().await?;
                out.changed = true;
                // If it fails they go with the next one.
                let _ = self.sync_once(server, avoid_snapshots).await;
            }
        }
        self.look_for_gap().await?;
        Ok(out)
    }

    /// Finds out what the journal lacks, when it may lack something.
    async fn look_for_gap(&mut self) -> Result<()> {
        if self.noted_to.is_none() {
            let base = self.unsynced_and_base().await?.1;
            let journal = journal::Journal::new(&self.journal_entries().await, base);
            self.gap = journal.gap();
            self.noted_to = Some(base);
        }
        Ok(())
    }

    /// Whether the journal lacks versions that [`Store::read_earlier`] can read
    /// with the connection of the last sync.
    pub(crate) fn can_read_earlier(&self) -> bool {
        self.gap.is_some() && self.connection.is_some()
    }

    /// [`Store::read_earlier_from`] the server of the last sync.
    pub(crate) async fn read_earlier(&mut self, limit: usize) {
        if let Some(mut connection) = self.connection.take() {
            let out = self.read_earlier_from(connection.start_sync(), limit).await;
            // After a failure the next sync goes on with it.
            if self.keep_connection || (out.is_ok() && self.gap.is_some()) {
                self.connection = Some(connection);
            }
        }
    }

    /// Reads at most `limit` of the versions the journal lacks: a device that
    /// started from a snapshot doesn't know when anything was changed.
    pub(crate) async fn read_earlier_from(
        &mut self,
        server: &mut Box<dyn Server>,
        limit: usize,
    ) -> Result<()> {
        let Some((from, to)) = self.gap else {
            return Ok(());
        };
        let read = restore::fetch_earlier(server.as_mut(), (from, to), limit).await?;
        self.gap = match read {
            Some(mut entry) => {
                entry.account = *self.seen.account.lock().unwrap_or_else(|e| e.into_inner());
                let read_to = entry.end();
                let waiting = {
                    let mut new = self.journal_new();
                    new.push(entry);
                    new.len()
                };
                if read_to == to || waiting >= SAVE_EARLIER_AT {
                    self.save_journal().await;
                }
                (read_to != to).then_some((read_to, to))
            }
            // What was read isn't there any more: from the start again.
            None if !from.is_nil() => Some((Uuid::nil(), to)),
            None => None,
        };
        Ok(())
    }

    /// The sync of [`Store::sync`] and, with `own`, [`Store::sync_own`].
    ///
    /// TaskChampion sends more than about 1 MB in several versions, and gets
    /// that wrong when the server has anything new: an upload that was stopped
    /// after its first version counts as finished the next time, and the later
    /// parts aren't compared with what other devices changed. So that much is
    /// combined with the server first ([`crate::restore`]), which leaves
    /// nothing to pull, and the upload stops if something comes in between.
    /// (Drop this with the next TaskChampion release, which has the fix.)
    async fn combine_or_sync(
        &mut self,
        server: &mut Box<dyn Server>,
        avoid_snapshots: bool,
        own: bool,
    ) -> Result<SyncOutcome> {
        self.ensure_writable()?;
        let mut lost = false;
        if !self.has_much_to_send().await? {
            match self.sync_once(server, avoid_snapshots).await {
                Err(VelvetError::HistoryMismatch(_) | VelvetError::UnknownAccount(_)) if own => {
                    lost = true;
                }
                out => return out,
            }
        }
        let before = self.index.clone();
        let mut put_back = 0;
        for _ in 0..COMBINE_AT_MOST {
            match self.combine(server, own).await? {
                Combined::Done(n, unknown) => {
                    lost |= unknown;
                    if lost {
                        put_back = put_back.max(n);
                    }
                }
                Combined::Changed => continue,
                Combined::NotOurs => return self.sync_once(server, avoid_snapshots).await,
            }
            let strict = crate::sync::Strict::new(server);
            let out = self.sync_once(&mut strict.server(), avoid_snapshots).await;
            let moved = strict.give_back(server);
            if out.is_err() && moved {
                continue;
            }
            return out.map(|o| SyncOutcome {
                changed: self.index != before,
                sent: o.sent,
                put_back,
            });
        }
        Err(VelvetError::SyncUnreachable(
            "the server changed during every try".into(),
        ))
    }

    /// Whether TaskChampion would send the unsynced operations in more than
    /// one version.
    async fn has_much_to_send(&mut self) -> Result<bool> {
        let ops = self.unsynced_operations().await?;
        let mut size = 0;
        Ok(ops.iter().any(|op| {
            size += serde_json::to_string(op).map_or(0, |s| s.len());
            size > SENT_AT_ONCE
        }))
    }

    /// Combines this device with all the server has, in one commit. What the
    /// server lacks is then unsynced, for the next sync to send.
    async fn combine(&mut self, server: &mut Box<dyn Server>, own: bool) -> Result<Combined> {
        let history = restore::fetch(server.as_mut()).await?;
        let device = self.device().await?;
        let base = device.base;
        let Some(plan) = restore::plan(&device, &history, own)? else {
            return Ok(Combined::NotOurs);
        };
        let mut take = self.begin();
        take.extend(plan.take);
        let expected = device.unsynced.clone();
        let account = *self.seen.account.lock().unwrap_or_else(|e| e.into_inner());
        let with = tap::Combine {
            base,
            unsynced: device.unsynced,
            entry: history.entry(account),
            give: plan.give,
        };
        *self.seen.combine.lock().unwrap_or_else(|e| e.into_inner()) = Some(with);
        let done = self.replica.commit_operations(take).await;
        *self.seen.combine.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Err(e) = done {
            let (now, on) = self.unsynced_and_base().await?;
            if on != base || now != expected {
                return Ok(Combined::Changed);
            }
            return Err(e.into());
        }
        self.save_journal().await;
        // What was undoable was worked out from other values.
        self.history = undo::History::new();
        self.refresh().await?;
        let unknown = !base.is_nil() && !history.has(base);
        Ok(Combined::Done(plan.put_back, unknown))
    }

    /// Where they are noted.
    pub(crate) fn journal(&self) -> journal::Slot {
        self.journal.clone()
    }

    /// Whether this replica held `account`'s tasks, under this key or one that
    /// was replaced since.
    pub(crate) async fn knows(&mut self, account: Uuid) -> Result<bool> {
        Ok(self.accounts().await?.contains(&account))
    }

    /// The client ids this replica's account had: from the journal, and from the
    /// settings record, which a device that joined later has too.
    pub(crate) async fn accounts(&mut self) -> Result<HashSet<Uuid>> {
        let mut all = journal::accounts(&self.journal_entries().await);
        let settings = self.load_data(META_UUID).await?;
        let settings = settings.and_then(|d| d.get(ACCOUNTS).map(String::from));
        if let Some(known) = restore::Accounts::read(settings.as_ref())
            && all.contains(&known.now)
        {
            all.extend(known.before);
        }
        Ok(all)
    }

    /// Uploads all that this device has to `cfg`'s account, which is empty, with
    /// the times it was changed at ([`restore::everything`]). The account had the
    /// ids in `before`. This replica stays as it is.
    pub(crate) async fn upload_copy(
        &mut self,
        cfg: &SyncConfig,
        before: Vec<Uuid>,
        restored: bool,
    ) -> Result<()> {
        // After a start from a snapshot; without its server, `modified` has to do.
        while self.can_read_earlier() {
            self.read_earlier(SAVE_EARLIER_AT).await;
        }
        let mut known = self.accounts().await?;
        known.extend(before);
        known.remove(&cfg.client_id);
        let accounts = restore::Accounts {
            now: cfg.client_id,
            before: known.into_iter().collect(),
            restored,
        };
        let device = self.device().await?;
        let all = restore::everything(&device, &accounts)?;
        let mut copy = Store::open_bare(InMemoryStorage::new(), self.tz).await?;
        copy.replica.commit_operations(all).await?;
        copy.sync(cfg).await?;
        Ok(())
    }

    /// This device's side of a combining.
    async fn device(&mut self) -> Result<restore::Device> {
        // The operations first: if anything is added after this, the commit
        // of the combining finds out.
        let (unsynced, base) = self.unsynced_and_base().await?;
        let records = self.export_all().await?.into_iter().collect();
        let entries = self.journal_entries().await;
        Ok(restore::Device {
            records,
            base,
            unsynced,
            journal: journal::Journal::new(&entries, base),
        })
    }

    /// Notes the syncs of this replica at `slot` from now on. With `fresh` the
    /// replica started over, and what is noted there isn't about it.
    pub(crate) async fn keep_journal(&mut self, slot: journal::Slot, fresh: bool) {
        if fresh && slot.clear().await.is_err() {
            // What it says is about the previous replica.
            return;
        }
        self.journal = slot;
        self.noted_to = None;
        self.save_journal().await;
    }

    /// A failure costs only precision (see [`journal`]): the entries stay with
    /// the store and the next sync tries again.
    pub(crate) async fn save_journal(&mut self) {
        let new = std::mem::take(&mut *self.journal_new());
        for e in new.iter().filter(|e| !e.earlier) {
            // Only what goes on from the last one surely leaves no gap.
            self.noted_to = self.noted_to.filter(|to| *to == e.parent).map(|_| e.end());
        }
        if new.is_empty() || matches!(self.journal.add(&new).await, Ok(true)) {
            return;
        }
        self.journal_new().splice(0..0, new);
    }

    fn journal_new(&self) -> std::sync::MutexGuard<'_, Vec<journal::Entry>> {
        self.seen.journal.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn journal_entries(&self) -> Vec<journal::Entry> {
        let mut entries = self.journal.read().await.unwrap_or_default();
        entries.extend(self.journal_new().iter().cloned());
        entries
    }

    /// One run of TaskChampion's sync.
    async fn sync_once(
        &mut self,
        server: &mut Box<dyn Server>,
        avoid_snapshots: bool,
    ) -> Result<SyncOutcome> {
        let before = self.index.clone();
        let pending = self
            .replica
            .num_local_operations()
            .await
            .map_err(map_sync_error)?;
        self.seen.idle_sync.store(false, Ordering::Relaxed);
        self.history.sync_starts();
        let synced = self.replica.sync(server, avoid_snapshots).await;
        self.save_journal().await;
        if synced.is_ok() && self.seen.idle_sync.load(Ordering::Relaxed) && !self.migrate_due {
            // Nothing was stored, so the index is still right.
            return Ok(SyncOutcome {
                changed: self.end_deleted_series().await?,
                sent: false,
                put_back: 0,
            });
        }
        // A failed sync may still have applied pulled versions, so always refresh.
        let all = self.all_data().await?;
        let legacy = holds_legacy(&all);
        self.index_from(all);
        // Records pulled from a device that still writes schema 2 (or a first
        // sync that brought schema 2 data to a device that already created
        // its settings) are migrated now. Data the pull showed to be from a
        // newer Velvet is left alone.
        // A failure here is not the sync's: the pulled data stays, the next
        // sync tries again, and the reason is kept for `migration_error`.
        if synced.is_ok() && !self.newer {
            let migrated = if legacy {
                self.migrate(false).await
            } else {
                Ok(false)
            };
            match migrated {
                Ok(true) => {
                    self.migration_error = None;
                    self.refresh().await?;
                }
                Ok(false) => self.migration_error = None,
                Err(e) => self.migration_error = Some(e.to_string()),
            }
            self.migrate_due = self.migration_error.is_some();
        }
        synced.map_err(map_sync_error)?;
        // The sync went through, and so did what it pulled: from here on
        // this device only reads.
        self.ensure_writable()?;
        self.end_deleted_series().await?;
        Ok(SyncOutcome {
            changed: self.index != before,
            sent: pending > 0,
            put_back: 0,
        })
    }

    // ---- helpers shared by command modules ----

    /// Starts the operations for one command. Every mutating command begins
    /// with this so a single `undo` reverts the whole command, also after it
    /// has synced.
    pub(crate) fn begin(&self) -> Operations {
        vec![Operation::UndoPoint]
    }

    /// Commits `ops` in one go, then refreshes the index.
    /// Does nothing when `ops` holds only undo points (a no-op command), so it
    /// does not use up a user undo step. `undo` can revert `ops` only if they
    /// start with an undo point (see [`Store::begin`]).
    pub(crate) async fn commit(&mut self, ops: Operations) -> Result<()> {
        self.commit_step(ops, false).await
    }

    /// [`Store::commit`] for a command after which the apps offer Undo even
    /// when it changed nothing: it uses up an undo step then too, so that Undo
    /// doesn't revert the command before it.
    pub(crate) async fn commit_or_nothing(&mut self, ops: Operations) -> Result<()> {
        let nothing = undo::first_change(&ops).is_none();
        self.commit(ops).await?;
        if nothing {
            self.history.add(undo::Step::Nothing);
        }
        Ok(())
    }

    /// [`Store::commit`] for an import, which `undo` reverts only until it
    /// syncs.
    pub(crate) async fn commit_import(&mut self, ops: Operations) -> Result<()> {
        self.commit_step(ops, true).await
    }

    async fn commit_step(&mut self, ops: Operations, import: bool) -> Result<()> {
        self.ensure_writable()?;
        if ops.iter().all(|o| matches!(o, Operation::UndoPoint)) {
            return Ok(());
        }
        let mut ops = ops;
        self.stamp_modified(&mut ops).await?;
        let step = match ops.first() {
            Some(Operation::UndoPoint) if import => Some(undo::Step::import(&ops)),
            Some(Operation::UndoPoint) => Some(self.command_step(&ops).await?),
            _ => None,
        };
        self.replica.commit_operations(ops).await?;
        if let Some(step) = step {
            self.history.add(step);
        }
        self.refresh().await
    }

    /// Writes every field again of the records that `ops` bring back from
    /// deleted. Another device may be blanking one ([`blank_old_deleted`]) that
    /// hasn't heard of it: these are later, so they win.
    async fn rewrite_revived(&mut self, ops: &mut Operations) -> Result<()> {
        let deleted = Some("deleted");
        let mut revived: HashMap<Uuid, HashSet<String>> = HashMap::new();
        for op in ops.iter() {
            if let Operation::Update {
                uuid,
                property,
                old_value,
                value,
                ..
            } = op
                && property == STATUS
                && old_value.as_deref() == deleted
                && value.as_deref() != deleted
            {
                revived.insert(*uuid, HashSet::from([MODIFIED.to_string()]));
            }
        }
        for op in ops.iter() {
            if let Operation::Update { uuid, property, .. } = op
                && let Some(written) = revived.get_mut(uuid)
            {
                written.insert(property.clone());
            }
        }
        for (uuid, written) in revived {
            let Some(data) = self.load_data(uuid).await? else {
                continue;
            };
            for (k, v) in data.iter().filter(|(k, _)| !written.contains(*k)) {
                ops.push(Operation::Update {
                    uuid,
                    property: k.clone(),
                    old_value: Some(v.clone()),
                    value: Some(v.clone()),
                    timestamp: chrono::Utc::now(),
                });
            }
        }
        Ok(())
    }

    /// Sets `modified` to now on every record `ops` create or change, unless
    /// `ops` set it themselves (a re-import keeps each record's own). The
    /// rejoin conflict check (`crate::rejoin`) compares edits against it.
    async fn stamp_modified(&mut self, ops: &mut Operations) -> Result<()> {
        self.rewrite_revived(ops).await?;
        if !self.clock_offset.is_zero() {
            for op in ops.iter_mut() {
                if let Operation::Update { timestamp, .. } = op {
                    *timestamp += self.clock_offset;
                }
            }
        }
        let mut touched = Vec::new();
        let mut skip = HashSet::new();
        for op in ops.iter() {
            match op {
                Operation::Update { uuid, property, .. } if property == MODIFIED => {
                    skip.insert(*uuid);
                }
                Operation::Create { uuid } | Operation::Update { uuid, .. } => {
                    touched.push(*uuid);
                }
                // A removed record takes no more updates.
                Operation::Delete { uuid, .. } => {
                    skip.insert(*uuid);
                }
                Operation::UndoPoint => {}
            }
        }
        touched.retain(|uuid| skip.insert(*uuid));
        // One read per record is a transaction each; a big batch reads all.
        let mut current: HashMap<Uuid, Option<String>> = HashMap::new();
        if touched.len() > STAMP_ONE_BY_ONE {
            for (uuid, data) in self.all_data().await? {
                current.insert(uuid, data.get(MODIFIED).map(String::from));
            }
        } else {
            for uuid in &touched {
                let data = self.load_data(*uuid).await?;
                current.insert(*uuid, data.and_then(|d| d.get(MODIFIED).map(String::from)));
            }
        }
        let now = self.now();
        let stamp = encode_ts(now);
        for uuid in touched {
            let old_value = current.remove(&uuid).flatten();
            // Never back: a stamp from a clock ahead of this one stays.
            if old_value
                .as_deref()
                .and_then(decode_ts)
                .is_some_and(|t| t.timestamp() >= now.timestamp())
            {
                continue;
            }
            ops.push(Operation::Update {
                uuid,
                property: MODIFIED.to_string(),
                old_value,
                value: Some(stamp.clone()),
                timestamp: now,
            });
        }
        Ok(())
    }

    /// Loads the stored data for `uuid`, if the record exists.
    pub(crate) async fn load_data(&mut self, uuid: Uuid) -> Result<Option<TaskData>> {
        Ok(self.replica.get_task_data(uuid).await?)
    }

    /// Every stored record, including deleted tasks and the meta record.
    pub(crate) async fn all_data(&mut self) -> Result<HashMap<Uuid, TaskData>> {
        Ok(self.replica.all_task_data().await?)
    }

    /// Rebuilds the index from storage.
    async fn refresh(&mut self) -> Result<()> {
        let all = self.all_data().await?;
        self.index_from(all);
        Ok(())
    }

    /// Rebuilds the index from `all`, every stored record.
    fn index_from(&mut self, all: HashMap<Uuid, TaskData>) {
        let tz = self.tz;
        let records = all.into_iter().map(|(uuid, data)| {
            let map: HashMap<String, String> =
                data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            (uuid, parse_record(uuid, &map, tz))
        });
        self.index = Arc::new(Index::from_records(records, tz));
        self.newer = self.index.meta.schema > SCHEMA_VERSION;
    }

    /// Refuses writes and syncs once the data is from a newer Velvet.
    fn ensure_writable(&self) -> Result<()> {
        if self.newer {
            return Err(VelvetError::UpdateRequired);
        }
        Ok(())
    }

    /// Why the migration after the last sync failed, if it did (the sync itself
    /// went through; the next one retries).
    pub fn migration_error(&self) -> Option<&str> {
        self.migration_error.as_deref()
    }

    /// Whether the data is from a newer Velvet (see [`Store::open_readable`]).
    pub fn needs_update(&self) -> bool {
        self.newer
    }

    /// The schema of the stored settings record (see [`schema_of`]).
    async fn stored_schema(&mut self) -> Result<Option<u32>> {
        let data = self.load_data(META_UUID).await?;
        Ok(data.and_then(|d| schema_of(&d, self.tz)))
    }

    /// Creates the settings record (schema 3) if absent, rejects schema 1
    /// data, and migrates schema 2 data. Deliberately has no undo point, so
    /// none of it is ever undoable.
    async fn ensure_schema(&mut self) -> Result<()> {
        let stored = self.stored_schema().await?;
        match stored {
            // Schema 1 stored the date in `due`; there is no migration.
            Some(1) => return Err(VelvetError::Corrupt("schema 1 data: re-import".into())),
            Some(_) => {}
            None => {
                let mut ops = Operations::new();
                // A synced record may already sit at `META_UUID` without being a settings
                // record: write onto it rather than creating it a second time.
                let mut data = match self.load_data(META_UUID).await? {
                    Some(existing) => existing,
                    None => TaskData::create(META_UUID, &mut ops),
                };
                write_meta_fields(&mut data, &MetaRecord::default(), None, &mut ops);
                self.replica.commit_operations(ops).await?;
            }
        }
        // A replica whose settings are still schema 2 migrates its own copy
        // of data some other device may have migrated, and edited since: its
        // changes are stamped with the epoch so any real edit wins.
        self.migrate(stored == Some(2)).await?;
        Ok(())
    }

    /// Brings every record that still holds schema 2 keys to schema 3 (see
    /// [`crate::migrate`]), in one commit; returns whether it wrote anything.
    /// Runs at open and after every sync, and costs one read of the records
    /// when there is nothing to do.
    ///
    /// The commit has no undo point of its own, and ends with one: a later
    /// `undo` reverts back to the last undo point, which must not reach the
    /// migration (an undo of the migration would put schema 2 keys under
    /// schema 3). It does not set `modified`: the migration is not an edit.
    ///
    /// `at_epoch`: stamp every change with the Unix epoch instead of now,
    /// except what this replica's own unsynced 0.7 edits decide: that takes
    /// the time of the edit (see [`crate::migrate::plan_at_epoch`]).
    /// TaskChampion resolves two updates of one property by the later
    /// timestamp (and, on a tie with different values, takes the server's), so
    /// a stale replica's migration never beats a later edit made elsewhere,
    /// and the server's copy of the same migration is adopted. The pass after
    /// a sync uses the current time: what it migrates are legacy values an
    /// older device wrote after the data was migrated, which are real edits.
    async fn migrate(&mut self, at_epoch: bool) -> Result<bool> {
        let mut all = self.all_data().await?;
        if !holds_legacy(&all) {
            return Ok(false);
        }
        let maps: HashMap<Uuid, HashMap<String, String>> = all
            .iter()
            .map(|(uuid, d)| {
                (
                    *uuid,
                    d.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                )
            })
            .collect();
        let mut ops = Operations::new();
        if at_epoch {
            // This replica's unsynced operations are all 0.7's: its settings
            // are still schema 2, so no Velvet ever wrote here.
            let mut local = crate::migrate::LocalWrites::new();
            for op in self.unsynced_operations().await? {
                if let Operation::Update {
                    uuid,
                    property,
                    value,
                    timestamp,
                    ..
                } = op
                {
                    let slot = local
                        .entry((uuid, property))
                        .or_insert((timestamp, value.clone()));
                    if timestamp >= slot.0 {
                        *slot = (timestamp, value);
                    }
                }
            }
            for (uuid, changes) in crate::migrate::plan_at_epoch(&maps, self.tz, &local) {
                let Some(data) = all.get(&uuid) else {
                    continue;
                };
                for (key, value, timestamp) in changes {
                    ops.push(Operation::Update {
                        uuid,
                        old_value: data.get(&key).map(String::from),
                        property: key,
                        value,
                        timestamp,
                    });
                }
            }
        } else {
            for (uuid, changes) in crate::migrate::plan(&maps, self.tz) {
                let Some(data) = all.get_mut(&uuid) else {
                    continue;
                };
                for (key, value) in changes {
                    data.update(key, value, &mut ops);
                }
            }
        }
        if ops.is_empty() {
            return Ok(false);
        }
        ops.push(Operation::UndoPoint);
        self.replica.commit_operations(ops).await?;
        Ok(true)
    }
}

/// The schema of the settings record `data`, if it is one: `velvet_schema`,
/// else the schema key of a schema 2 record, else 2.
fn schema_of(data: &TaskData, tz: Tz) -> Option<u32> {
    let map: HashMap<String, String> = data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    if !matches!(parse_record(META_UUID, &map, tz), Record::Meta(_)) {
        return None;
    }
    let read = |k: &str| {
        map.get(k)
            .filter(|v| !v.is_empty())
            .and_then(|v| v.parse().ok())
    };
    Some(
        read(crate::keys::SCHEMA)
            .or_else(|| read(legacy::SCHEMA))
            .unwrap_or(2),
    )
}

/// Whether any record still holds a schema 2 key.
fn holds_legacy(all: &HashMap<Uuid, TaskData>) -> bool {
    all.values().any(|d| legacy::ALL.iter().any(|k| d.has(k)))
}

/// Empties every task and list deleted and not modified for 180 days: only its
/// id, `status` and `modified` stay. TaskChampion's `expire_tasks` removes such a
/// record, and then a device or a server that still has the task can't tell that
/// it was deleted, and brings it back.
///
/// The changes have the time of the deletion, so every device ends up with the
/// same record, and a later change made elsewhere wins.
fn blank_old_deleted(
    all: &HashMap<Uuid, TaskData>,
    now: chrono::DateTime<chrono::Utc>,
) -> Operations {
    let limit = now - chrono::Duration::days(180);
    let mut ops = Operations::new();
    for (uuid, d) in all {
        let modified = d.get(MODIFIED).and_then(decode_ts);
        let Some(at) = modified.filter(|t| *t < limit) else {
            continue;
        };
        if d.get(STATUS) != Some("deleted") || *uuid == META_UUID {
            continue;
        }
        for (k, v) in d.iter().filter(|(k, _)| *k != STATUS && *k != MODIFIED) {
            ops.push(Operation::Update {
                uuid: *uuid,
                property: k.clone(),
                old_value: Some(v.clone()),
                value: None,
                timestamp: at,
            });
        }
    }
    ops
}

/// Whether `records` hold at least one task or list that is not deleted.
/// Completed tasks count; the meta record never does. The time zone passed to
/// `parse_record` is irrelevant here: it affects only date fields, never
/// whether a record is a live task or list.
pub(crate) fn has_data(records: &HashMap<Uuid, TaskData>) -> bool {
    records.iter().any(|(uuid, data)| {
        let map: HashMap<String, String> =
            data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        match parse_record(*uuid, &map, chrono_tz::UTC) {
            Record::Task(t) => t.status != crate::model::TaskStatus::Deleted,
            Record::List(l) => !l.deleted,
            Record::Meta(_) | Record::Ignored => false,
        }
    })
}

/// Building blocks for joining a sync key (see `join`).
impl<S: Storage> Store<S> {
    /// Local records whose uuid is not in `remote`, excluding the meta record.
    pub(crate) async fn own_records(
        &mut self,
        remote: &HashSet<Uuid>,
    ) -> Result<HashMap<Uuid, TaskData>> {
        let mut all = self.all_data().await?;
        all.retain(|uuid, _| *uuid != META_UUID && !remote.contains(uuid));
        Ok(all)
    }

    /// Every record, meta and deleted ones included, as plain property maps.
    pub(crate) async fn export_all(&mut self) -> Result<Vec<(Uuid, HashMap<String, String>)>> {
        Ok(self
            .all_data()
            .await?
            .into_iter()
            .map(|(uuid, data)| {
                (
                    uuid,
                    data.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                )
            })
            .collect())
    }

    /// Commits each record as new, unsynced operations (a Create unless the
    /// record exists here already, then one Update per property), with no
    /// undo point.
    pub(crate) async fn import_as_new(
        &mut self,
        recs: Vec<(Uuid, HashMap<String, String>)>,
    ) -> Result<()> {
        let mut ops = Operations::new();
        for (uuid, props) in recs {
            let mut data = match self.load_data(uuid).await? {
                Some(existing) => existing,
                None => TaskData::create(uuid, &mut ops),
            };
            for (k, v) in props {
                data.update(k, Some(v), &mut ops);
            }
        }
        self.commit(ops).await
    }

    /// Writes every meta field as a fresh operation, with no undo point.
    pub(crate) async fn write_meta(&mut self, meta: &MetaRecord) -> Result<()> {
        let mut ops = Operations::new();
        let mut data = match self.load_data(META_UUID).await? {
            Some(existing) => existing,
            None => TaskData::create(META_UUID, &mut ops),
        };
        force_meta_fields(&mut data, meta, &mut ops);
        self.commit(ops).await
    }

    /// The time zone the store currently uses.
    pub(crate) fn tz(&self) -> Tz {
        self.tz
    }

    /// Whether the replica holds operations not yet synced.
    pub(crate) async fn has_unsynced_ops(&mut self) -> Result<bool> {
        Ok(self.replica.num_local_operations().await? > 0)
    }

    /// Every operation not yet synced, undo points included, in order.
    pub async fn unsynced_operations(&mut self) -> Result<Vec<Operation>> {
        Ok(self.unsynced_and_base().await?.0)
    }

    /// [`Store::unsynced_operations`], and the version this replica last synced.
    async fn unsynced_and_base(&mut self) -> Result<(Vec<Operation>, Uuid)> {
        *self.want.lock().unwrap_or_else(|e| e.into_inner()) = tap::Want::Armed;
        let counted = self.replica.num_local_operations().await;
        let got = std::mem::take(&mut *self.want.lock().unwrap_or_else(|e| e.into_inner()));
        counted?;
        match got {
            tap::Want::Got(ops, base) => Ok((ops, base)),
            // TaskChampion counted without reading through the storage.
            _ => Err(VelvetError::Corrupt(
                "couldn't read the unsynced changes".into(),
            )),
        }
    }

    /// Replays the device's unsynced `edits` onto this (freshly pulled)
    /// replica with the conflict check ([`crate::rejoin::plan`]), commits
    /// them as new unsynced operations without an undo point, and returns
    /// how many records got an applied edit and how many lost one (see
    /// [`crate::rejoin::Plan`]).
    pub async fn replay(&mut self, edits: &crate::rejoin::Edits) -> Result<(usize, usize)> {
        use crate::rejoin::Change;
        let server: HashMap<Uuid, crate::rejoin::TaskMap> =
            self.export_all().await?.into_iter().collect();
        let crate::rejoin::Plan {
            changes,
            applied,
            left_out,
        } = crate::rejoin::plan(edits, &server);
        let mut ops = Operations::new();
        let mut open: HashMap<Uuid, TaskData> = HashMap::new();
        for change in changes {
            match change {
                Change::Create(uuid) => {
                    open.insert(uuid, TaskData::create(uuid, &mut ops));
                }
                Change::Update {
                    uuid,
                    property,
                    value,
                } => {
                    let data = match open.entry(uuid) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            match self.replica.get_task_data(uuid).await? {
                                Some(data) => e.insert(data),
                                None => continue,
                            }
                        }
                    };
                    data.update(property, value, &mut ops);
                }
                Change::Delete(uuid) => {
                    let data = match open.remove(&uuid) {
                        Some(data) => Some(data),
                        None => self.load_data(uuid).await?,
                    };
                    if let Some(mut data) = data {
                        data.delete(&mut ops);
                    }
                }
            }
        }
        self.commit(ops).await?;
        Ok((applied, left_out))
    }

    /// Unsynced local operations (for tests).
    #[cfg(test)]
    pub(crate) async fn num_local_operations(&mut self) -> Result<usize> {
        Ok(self.replica.num_local_operations().await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::mem_store;

    const TZ: chrono_tz::Tz = chrono_tz::UTC;

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn meta_created_once() {
        use crate::keys::META_UUID;
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        // `TempDir` removes the directory even if an assertion panics.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let open = || SqliteStorage::new(dir, AccessMode::ReadWrite, true);

        let mut first = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let n1 = first.replica.num_local_operations().await.unwrap();
        assert!(n1 > 0);
        drop(first);

        let mut second = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let n2 = second.replica.num_local_operations().await.unwrap();
        assert_eq!(n1, n2, "reopening must not write the meta record again");
        assert_eq!(second.index().meta.schema, 3);
        // Setup is not undoable.
        assert!(!second.undo().await.unwrap());
        assert!(
            second
                .replica
                .get_task_data(META_UUID)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn schema1_is_rejected_at_open() {
        use crate::error::VelvetError;
        use crate::keys::{META_UUID, SCHEMA};
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert_eq!(s.index().meta.schema, 3);
        // Rewrite the stored meta record as schema 1, then reopen through `Store::open`.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        data.update(SCHEMA, Some("1".to_string()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        drop(s);
        let err = Store::open(open().await.unwrap(), TZ).await.err().unwrap();
        assert!(
            matches!(&err, VelvetError::Corrupt(m) if m == "schema 1 data: re-import"),
            "{err:?}"
        );
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn open_blanks_old_deleted_tasks() {
        use crate::keys::{MODIFIED, encode_ts};
        use crate::model::{ListKey, NewTask};
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        let new = |title: &str| NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
            nag: None,
            priority: None,
            tags: vec![],
        };
        let (old, recent) = (
            s.add_task(new("old")).await.unwrap(),
            s.add_task(new("recent")).await.unwrap(),
        );
        s.delete_task(old).await.unwrap();
        s.delete_task(recent).await.unwrap();
        // Back-date `old` past 180 days; `recent` keeps its stamp.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(old.0).await.unwrap().unwrap();
        let when = chrono::Utc::now() - chrono::Duration::days(181);
        data.update(MODIFIED, Some(encode_ts(when)), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        drop(s);

        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        // The record stays, so that it can't be taken for one that was lost.
        let data = s.load_data(old.0).await.unwrap().unwrap();
        let mut left: Vec<_> = data.iter().map(|(k, v)| (&**k, v.clone())).collect();
        left.sort();
        assert_eq!(
            left,
            [("modified", encode_ts(when)), ("status", "deleted".into())]
        );
        // Every device makes the same change, and a later one wins.
        for op in s.unsynced_operations().await.unwrap() {
            if let taskchampion::Operation::Update {
                uuid,
                value: None,
                timestamp,
                ..
            } = op
            {
                assert_eq!((uuid, timestamp.timestamp()), (old.0, when.timestamp()));
            }
        }
        let data = s.load_data(recent.0).await.unwrap().unwrap();
        assert_eq!(data.get("description"), Some("recent"));
        // Once is enough.
        let sent = s.num_local_operations().await.unwrap();
        drop(s);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert_eq!(s.num_local_operations().await.unwrap(), sent);
        // An undo doesn't bring it back.
        assert!(!s.undo().await.unwrap());
    }

    fn full_reads<S: taskchampion::storage::Storage>(s: &super::Store<S>) -> usize {
        s.seen.full_reads.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn sync_completes<S: taskchampion::storage::Storage>(s: &super::Store<S>) -> usize {
        s.seen
            .sync_completes
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn opening_current_data_reads_the_records_once() {
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        s.create_list("Work").await.unwrap();
        let before = s.index().clone();
        drop(s);

        let s = Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert_eq!(full_reads(&s), 1);
        assert_eq!(*s.index(), before);
    }

    /// Taskwarrior removes a deleted task after as many days.
    #[tokio::test]
    #[cfg(feature = "native")]
    async fn open_blanks_at_taskchampions_limit() {
        use crate::keys::{MODIFIED, encode_ts};
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let limit = chrono::Duration::days(180);
        let minute = chrono::Duration::minutes(1);
        for (status, age, kept) in [
            ("deleted", limit - minute, true),
            ("deleted", limit + minute, false),
            ("completed", limit + minute, true),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
            let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
            let uuid = Uuid::new_v4();
            let mut ops = taskchampion::Operations::new();
            let mut data = taskchampion::TaskData::create(uuid, &mut ops);
            data.update("status", Some(status.into()), &mut ops);
            data.update("description", Some("x".into()), &mut ops);
            let modified = encode_ts(chrono::Utc::now() - age);
            data.update(MODIFIED, Some(modified), &mut ops);
            s.replica.commit_operations(ops).await.unwrap();
            drop(s);
            let mut s = Store::open(open().await.unwrap(), TZ).await.unwrap();
            let data = s.load_data(uuid).await.unwrap().unwrap();
            assert_eq!(data.has("description"), kept, "{status} {age}");
        }
    }

    /// Current settings don't mean every record is current: a migration after
    /// a sync may have failed. Opening tries it again.
    #[tokio::test]
    #[cfg(feature = "native")]
    async fn open_migrates_a_leftover_record_under_current_settings() {
        use crate::store::Store;
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = Store::open(open().await.unwrap(), NY).await.unwrap();
        let leftover = legacy_task("t");
        commit_legacy(&mut s, &[(Uuid::from_u128(1), &as_refs(&leftover))]).await;
        drop(s);
        let mut s = Store::open(open().await.unwrap(), NY).await.unwrap();
        let data = s.load_data(Uuid::from_u128(1)).await.unwrap().unwrap();
        assert!(!has_legacy_key(&data));
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn a_connection_is_kept_only_for_the_same_session_and_key() {
        use crate::error::VelvetError;
        use crate::test_support::{Account, spawn_velvet_server};
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let acct = Account::new(&srv).await;
        let cfg = acct.config(false);
        let mut s = mem_store(TZ).await;
        s.create_list("One").await.unwrap();
        s.sync(&cfg).await.unwrap();
        assert!(s.connection.is_none(), "kept outside a browser");
        s.keep_connection = true;
        s.sync(&cfg).await.unwrap();
        let first = s.connection.as_ref().unwrap().id();
        s.create_list("Two").await.unwrap();
        assert!(s.sync(&cfg).await.unwrap().sent);
        let again = s.connection.as_ref().unwrap().id();
        assert!(std::sync::Arc::ptr_eq(&first, &again), "not kept");

        // Something to pull, so that the key matters.
        let mut other = mem_store(TZ).await;
        other
            .sync(&acct.device().await.config(false))
            .await
            .unwrap();
        other.create_list("Three").await.unwrap();
        other
            .sync(&acct.device().await.config(false))
            .await
            .unwrap();

        let mut wrong_key = cfg.clone();
        wrong_key.secret = b"another secret".to_vec();
        let e = s.sync(&wrong_key).await.unwrap_err();
        assert!(matches!(e, VelvetError::SyncRejected(_)), "{e:?}");
        assert!(s.connection.is_none(), "kept after a failure");

        s.sync(&cfg).await.unwrap();
        assert_eq!(s.index().lists.len(), 3);
        let mut no_session = cfg.clone();
        no_session.url = cfg.url.replace(acct.session.as_str(), &"A".repeat(43));
        assert_ne!(no_session.url, cfg.url);
        let e = s.sync(&no_session).await.unwrap_err();
        assert!(matches!(e, VelvetError::SignedOut), "{e:?}");
    }

    #[tokio::test]
    async fn a_sync_with_nothing_to_do_ends_early() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        let mut b = mem_store(TZ).await;
        a.create_list("One").await.unwrap();
        assert!(a.sync_with(&mut sa, false).await.unwrap().sent);

        let (reads, completes) = (full_reads(&a), sync_completes(&a));
        let before = a.index().clone();
        let out = a.sync_with(&mut sa, false).await.unwrap();
        assert!(!out.changed && !out.sent);
        assert_eq!(*a.index(), before);
        assert_eq!(sync_completes(&a), completes);
        assert_eq!(full_reads(&a), reads);

        // An undo point alone is nothing to send, but it has to be marked as
        // synced: an undo must not reach back over the sync.
        a.replica
            .commit_operations(vec![Operation::UndoPoint])
            .await
            .unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        assert_eq!(sync_completes(&a), completes + 1);
        assert!(a.unsynced_operations().await.unwrap().is_empty());

        // Something to pull is never skipped.
        b.create_list("Two").await.unwrap();
        b.sync_with(&mut sb, false).await.unwrap();
        assert!(a.sync_with(&mut sa, false).await.unwrap().changed);
        assert_eq!(a.index().lists.len(), 2);
        assert_eq!(sync_completes(&a), completes + 1);
    }

    fn new_task(title: &str) -> crate::model::NewTask {
        crate::model::NewTask {
            list: crate::model::ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
            nag: None,
            priority: None,
            tags: vec![],
        }
    }

    /// How many operations of `uuid` the storage holds, sent or not.
    async fn stored_ops<S: taskchampion::storage::Storage>(
        s: &mut super::Store<S>,
        uuid: Uuid,
    ) -> usize {
        s.replica.get_task_operations(uuid).await.unwrap().len()
    }

    #[cfg(feature = "native")]
    async fn sqlite(dir: &std::path::Path) -> taskchampion::SqliteStorage {
        use taskchampion::storage::AccessMode;
        taskchampion::SqliteStorage::new(dir, AccessMode::ReadWrite, true)
            .await
            .unwrap()
    }

    async fn stores_no_history<S: taskchampion::storage::Storage>(mut b: super::Store<S>) {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        let from_a = a.add_task(new_task("from a")).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        let from_b = b.add_task(new_task("from b")).await.unwrap();
        // Pulls and sends in one sync.
        b.sync_with(&mut sb, false).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        assert_eq!(b.index().tasks.len(), 2);
        assert_eq!(a.index().tasks, b.index().tasks);
        for id in [from_a, from_b] {
            assert_eq!(stored_ops(&mut a, id.0).await, 0);
            assert_eq!(stored_ops(&mut b, id.0).await, 0);
        }
        assert!(b.unsynced_operations().await.unwrap().is_empty());
        // What was sent is undone by a new change, which goes out too.
        assert!(b.undo().await.unwrap());
        assert!(b.sync_with(&mut sb, false).await.unwrap().sent);
        a.sync_with(&mut sa, false).await.unwrap();
        assert_eq!(a.index().tasks, b.index().tasks);
    }

    /// Nothing reads the operations of earlier syncs, and on IndexedDB they
    /// cost more than the rest of a sync.
    #[tokio::test]
    async fn a_sync_stores_no_history() {
        stores_no_history(mem_store(TZ).await).await;
        #[cfg(feature = "native")]
        {
            let tmp = tempfile::tempdir().unwrap();
            let b = super::Store::open(sqlite(tmp.path()).await, TZ)
                .await
                .unwrap();
            stores_no_history(b).await;
        }
    }

    /// Operations from before this version stay where they are, and are
    /// never sent again.
    #[tokio::test]
    #[cfg(feature = "native")]
    async fn old_history_is_left_alone() {
        use crate::store::Store;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let tmp = tempfile::tempdir().unwrap();
        let mut s = Store::open(sqlite(tmp.path()).await, TZ).await.unwrap();
        let old = s.add_task(new_task("old")).await.unwrap();
        drop(s);
        // As TaskChampion syncs by itself: it keeps the operations.
        let mut raw = taskchampion::Replica::new(sqlite(tmp.path()).await);
        raw.sync(&mut sa, false).await.unwrap();
        let kept = raw.get_task_operations(old.0).await.unwrap().len();
        assert!(kept > 0);
        drop(raw);

        let mut s = Store::open(sqlite(tmp.path()).await, TZ).await.unwrap();
        let new = s.add_task(new_task("new")).await.unwrap();
        let sent = shared.borrow().versions.len();
        s.sync_with(&mut sa, false).await.unwrap();
        s.sync_with(&mut sa, false).await.unwrap();
        assert_eq!(shared.borrow().versions.len(), sent + 1);
        assert_eq!(stored_ops(&mut s, old.0).await, kept);
        assert_eq!(stored_ops(&mut s, new.0).await, 0);
        let mut b = mem_store(TZ).await;
        b.sync_with(&mut sb, false).await.unwrap();
        assert_eq!(b.index().tasks, s.index().tasks);
    }

    /// What a join on a new device relies on: a bare store counts as empty, so
    /// it starts from the snapshot and replays only what came after it.
    #[tokio::test]
    async fn a_bare_store_starts_from_the_snapshot() {
        use taskchampion::storage::inmemory::InMemoryStorage;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        shared.borrow_mut().wants_snapshots = true;
        let mut a = mem_store(TZ).await;
        for i in 0..5 {
            a.add_task(new_task(&format!("t{i}"))).await.unwrap();
            a.sync_with(&mut sa, false).await.unwrap();
        }
        shared.borrow_mut().wants_snapshots = false;
        a.add_task(new_task("later")).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();

        shared.borrow_mut().pulled = 0;
        let mut b = super::Store::open_bare(InMemoryStorage::new(), TZ)
            .await
            .unwrap();
        b.sync_with(&mut sb, false).await.unwrap();
        assert_eq!(shared.borrow().pulled, 1);
        assert_eq!(b.index(), a.index());
        assert!(b.unsynced_operations().await.unwrap().is_empty());
    }

    /// A device that never synced has only its settings, here with a new name.
    async fn joins_in_place<S: taskchampion::storage::Storage>(storage: S) {
        use crate::model::ListKey;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        shared.borrow_mut().wants_snapshots = true;
        let mut a = mem_store(TZ).await;
        a.add_task(new_task("one")).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        shared.borrow_mut().wants_snapshots = false;
        for title in ["two", "three"] {
            a.add_task(new_task(title)).await.unwrap();
            a.sync_with(&mut sa, false).await.unwrap();
        }

        let mut b = super::Store::open(storage, TZ).await.unwrap();
        b.rename_list(&ListKey::MyTasks, "Mine").await.unwrap();
        let (index, ops) = (b.index_arc(), b.unsynced_operations().await.unwrap());
        // It fails after the snapshot and a version: all of it is undone.
        shared.borrow_mut().pulled = 0;
        shared.borrow_mut().fail_after = Some(1);
        b.seen
            .drops_settings
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(b.sync_with(&mut sb, false).await.is_err());
        assert_eq!(*b.index_arc(), *index);
        assert_eq!(b.unsynced_operations().await.unwrap(), ops);

        shared.borrow_mut().pulled = 0;
        shared.borrow_mut().fail_after = None;
        b.seen
            .drops_settings
            .store(true, std::sync::atomic::Ordering::Relaxed);
        b.sync_with(&mut sb, false).await.unwrap();
        assert_eq!(shared.borrow().pulled, 2, "from the snapshot");
        assert_eq!(b.index(), a.index());
        assert_eq!(shared.borrow().versions.len(), 3, "nothing was sent");
        assert!(b.unsynced_operations().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_new_device_syncs_in_place_of_its_settings() {
        use taskchampion::storage::inmemory::InMemoryStorage;
        joins_in_place(InMemoryStorage::new()).await;
        #[cfg(feature = "native")]
        {
            use taskchampion::{SqliteStorage, storage::AccessMode};
            let tmp = tempfile::tempdir().unwrap();
            let s = SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
            joins_in_place(s.await.unwrap()).await;
        }
    }

    /// Another process (`velvet add` during `velvet login`) adds a task once
    /// this one has looked: the sync sees it and leaves everything alone.
    #[cfg(feature = "native")]
    #[tokio::test]
    async fn a_task_added_meanwhile_is_not_replaced() {
        use taskchampion::{SqliteStorage, storage::AccessMode};
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        a.add_task(new_task("theirs")).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();

        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut b = super::Store::open(open().await.unwrap(), TZ).await.unwrap();
        assert!(b.holds_only_settings().await.unwrap());
        let mut other = super::Store::open(open().await.unwrap(), TZ).await.unwrap();
        let mine = other.add_task(new_task("mine")).await.unwrap();

        b.seen
            .drops_settings
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(b.sync_with(&mut sb, false).await.is_err());
        assert!(b.seen.holds_more.load(std::sync::atomic::Ordering::Relaxed));
        // The usual sync then keeps both.
        b.sync_with(&mut sb, false).await.unwrap();
        assert_eq!(b.index().tasks.len(), 2);
        assert!(b.index().tasks.contains_key(&mine));
    }

    #[tokio::test]
    async fn a_failed_sync_keeps_the_unsent_edits() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        let mut b = mem_store(TZ).await;
        a.add_task(new_task("from a")).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        b.add_task(new_task("from b")).await.unwrap();
        let unsent = b.unsynced_operations().await.unwrap();
        shared.borrow_mut().fail_add = true;
        b.sync_with(&mut sb, false).await.unwrap_err();
        assert_eq!(b.unsynced_operations().await.unwrap(), unsent);
        shared.borrow_mut().fail_add = false;
        assert!(b.sync_with(&mut sb, false).await.unwrap().sent);
        a.sync_with(&mut sa, false).await.unwrap();
        assert_eq!(a.index().tasks.len(), 2);
        assert_eq!(a.index().tasks, b.index().tasks);
    }

    /// Too many to take out one by one: TaskChampion marks them instead.
    #[tokio::test]
    async fn a_big_upload_still_completes() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        let mut b = mem_store(TZ).await;
        for i in 0..40 {
            a.add_task(new_task(&format!("t{i}"))).await.unwrap();
        }
        assert!(a.unsynced_operations().await.unwrap().len() > super::tap::REMOVE_AT_MOST);
        a.sync_with(&mut sa, false).await.unwrap();
        assert!(a.unsynced_operations().await.unwrap().is_empty());
        assert!(!a.sync_with(&mut sa, false).await.unwrap().sent);
        b.sync_with(&mut sb, false).await.unwrap();
        assert_eq!(a.index().tasks, b.index().tasks);
    }

    #[tokio::test]
    async fn a_sync_reads_the_tasks_once() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        let mut b = mem_store(TZ).await;
        a.sync_with(&mut sa, false).await.unwrap();
        b.sync_with(&mut sb, false).await.unwrap();

        a.add_task(new_task("t")).await.unwrap();
        let reads = full_reads(&a);
        assert!(a.sync_with(&mut sa, false).await.unwrap().sent);
        assert_eq!(full_reads(&a), reads + 1, "sending");
        a.sync_with(&mut sa, false).await.unwrap();
        assert_eq!(full_reads(&a), reads + 1, "nothing to do");
        let reads = full_reads(&b);
        assert!(b.sync_with(&mut sb, false).await.unwrap().changed);
        assert_eq!(full_reads(&b), reads + 1, "receiving");
    }

    /// The migration after a sync is tried again by the next one, even when
    /// that has nothing else to do.
    #[tokio::test]
    async fn a_sync_with_nothing_to_do_still_retries_a_failed_migration() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut server: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s = mem_store_in(NY).await;
        commit_legacy(&mut s, &[(Uuid::from_u128(1), &as_refs(&legacy_task("t")))]).await;
        // As a sync leaves it whose migration failed: all synced, not migrated.
        s.replica.sync(&mut server, false).await.unwrap();
        s.migration_error = Some("disk full".into());
        s.migrate_due = true;

        s.sync_with(&mut server, false).await.unwrap();
        let data = s.load_data(Uuid::from_u128(1)).await.unwrap().unwrap();
        assert!(!has_legacy_key(&data));
        assert_eq!(s.migration_error(), None);
    }

    #[tokio::test]
    async fn ensure_schema_with_non_meta_record_at_meta_uuid() {
        use crate::keys::{KIND, KIND_SETTINGS, META_UUID, STATUS};
        let mut s = mem_store(TZ).await;
        // Turn the meta record into a plain pending task titled "x".
        let mut ops = taskchampion::Operations::new();
        let mut data = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        data.update(KIND, None, &mut ops);
        data.update(STATUS, Some("pending".to_string()), &mut ops);
        data.update("description", Some("x".to_string()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        let before = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        assert_eq!(before.get(KIND), None);

        s.ensure_schema().await.unwrap();
        s.refresh().await.unwrap();
        let after = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        assert_eq!(after.get(KIND), Some(KIND_SETTINGS));
        assert_eq!(s.index().meta.schema, 3);
        let creates = s
            .replica
            .get_task_operations(META_UUID)
            .await
            .unwrap()
            .iter()
            .filter(|o| matches!(o, taskchampion::Operation::Create { .. }))
            .count();
        assert_eq!(creates, 1, "the existing record must not be created again");
    }

    fn modified_of(data: &taskchampion::TaskData) -> Option<i64> {
        data.get(crate::keys::MODIFIED)
            .and_then(crate::keys::decode_ts)
            .map(|t| t.timestamp())
    }

    #[tokio::test]
    async fn commands_stamp_modified() {
        use crate::model::{ListKey, NewTask, TaskPatch};
        let mut s = mem_store(TZ).await;
        let before = chrono::Utc::now().timestamp();
        let id = s
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: "a".into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
                nag: None,
                priority: None,
                tags: vec![],
            })
            .await
            .unwrap();
        let created = modified_of(&s.load_data(id.0).await.unwrap().unwrap()).unwrap();
        assert!(created >= before, "{created} < {before}");
        // Back-date it, then edit: the stamp moves to now, once per record.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(id.0).await.unwrap().unwrap();
        data.update(crate::keys::MODIFIED, Some("1000".into()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        s.update_task(
            id,
            TaskPatch {
                title: Some("b".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let ops = s.replica.get_undo_operations().await.unwrap();
        let stamps: Vec<_> = ops
            .iter()
            .filter(|o| matches!(o, Operation::Update { property, .. } if property == crate::keys::MODIFIED))
            .collect();
        assert_eq!(stamps.len(), 1, "{ops:?}");
        assert!(
            matches!(stamps[0], Operation::Update { old_value, .. } if old_value.as_deref() == Some("1000"))
        );
        assert!(modified_of(&s.load_data(id.0).await.unwrap().unwrap()).unwrap() >= before);
        // Undo restores the old stamp with the old title.
        assert!(s.undo().await.unwrap());
        assert_eq!(
            modified_of(&s.load_data(id.0).await.unwrap().unwrap()),
            Some(1000)
        );
    }

    #[tokio::test]
    async fn stamping_many_records_and_a_stamp_ahead() {
        let mut s = mem_store(TZ).await;
        let before = chrono::Utc::now().timestamp();
        // More records than are read one by one.
        let ids: Vec<Uuid> = (0..20).map(|i| Uuid::from_u128(100 + i)).collect();
        let recs = ids
            .iter()
            .map(|u| {
                let props = std::collections::HashMap::from([
                    ("description".to_string(), "x".to_string()),
                    ("status".to_string(), "pending".to_string()),
                ]);
                (*u, props)
            })
            .collect();
        s.import_as_new(recs).await.unwrap();
        for u in &ids {
            let m = modified_of(&s.load_data(*u).await.unwrap().unwrap()).unwrap();
            assert!(m >= before, "{m}");
        }
        // A stamp from a clock ahead of this one is not moved back.
        let mut ops = taskchampion::Operations::new();
        let mut data = s.load_data(ids[0]).await.unwrap().unwrap();
        data.update(crate::keys::MODIFIED, Some("4000000000".into()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        s.update_task(
            crate::model::TaskId(ids[0]),
            crate::model::TaskPatch {
                title: Some("y".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(
            modified_of(&s.load_data(ids[0]).await.unwrap().unwrap()),
            Some(4000000000)
        );
    }

    #[tokio::test]
    async fn a_given_modified_is_kept() {
        // A re-import (`upload_to_server`) carries each record's own stamp.
        let mut s = mem_store(TZ).await;
        let u = Uuid::from_u128(7);
        let props = std::collections::HashMap::from([
            ("description".to_string(), "x".to_string()),
            ("status".to_string(), "pending".to_string()),
            (crate::keys::MODIFIED.to_string(), "1234".to_string()),
        ]);
        s.import_as_new(vec![(u, props)]).await.unwrap();
        assert_eq!(
            modified_of(&s.load_data(u).await.unwrap().unwrap()),
            Some(1234)
        );
    }

    #[tokio::test]
    async fn noop_command_does_not_consume_undo_step() {
        let mut s = mem_store(TZ).await;
        let k = s.create_list("Work").await.unwrap();
        s.rename_list(&k, "Work").await.unwrap();
        s.set_list_sort(&k, crate::SortMode::MyOrder).await.unwrap();
        assert!(s.undo().await.unwrap());
        assert_eq!(
            crate::views::lists(
                s.index(),
                crate::test_support::today(),
                crate::test_support::now()
            )
            .len(),
            1,
            "undo reverted the create"
        );
        assert!(!s.undo().await.unwrap());
    }

    use std::cell::RefCell;
    use taskchampion::Operation;
    use uuid::Uuid;
    type Result<T> = std::result::Result<T, taskchampion::Error>;
    use std::rc::Rc;
    use taskchampion::server::{
        AddVersionResult, GetVersionResult, HistorySegment, Server, Snapshot, SnapshotUrgency,
        VersionId,
    };

    /// In-memory server shared between replicas; can be told to reject pushes,
    /// or to take them and fail before it answers.
    #[derive(Default)]
    pub(super) struct Shared {
        /// Fails once this many versions were handed out.
        fail_after: Option<usize>,
        versions: Vec<(VersionId, VersionId, HistorySegment)>,
        pub(super) fail_add: bool,
        pub(super) lose_answer: bool,
        snapshot: Option<(VersionId, Snapshot)>,
        wants_snapshots: bool,
        /// How many versions were handed out.
        pulled: usize,
    }
    pub(super) struct FakeServer(pub(super) Rc<RefCell<Shared>>);

    #[async_trait::async_trait(?Send)]
    impl Server for FakeServer {
        async fn add_version(
            &mut self,
            parent: VersionId,
            seg: HistorySegment,
        ) -> Result<(AddVersionResult, SnapshotUrgency)> {
            let mut s = self.0.borrow_mut();
            if s.fail_add {
                return Err(taskchampion::Error::Server("push failed".into()));
            }
            let latest = s.versions.last().map(|v| v.0).unwrap_or(Uuid::nil());
            if latest != parent {
                return Ok((
                    AddVersionResult::ExpectedParentVersion(latest),
                    SnapshotUrgency::None,
                ));
            }
            let id = Uuid::new_v4();
            s.versions.push((id, parent, seg));
            if s.lose_answer {
                return Err(taskchampion::Error::Server("no answer".into()));
            }
            let urgency = if s.wants_snapshots {
                SnapshotUrgency::High
            } else {
                SnapshotUrgency::None
            };
            Ok((AddVersionResult::Ok(id), urgency))
        }
        async fn get_child_version(&mut self, parent: VersionId) -> Result<GetVersionResult> {
            let mut s = self.0.borrow_mut();
            if s.fail_after.is_some_and(|n| s.pulled >= n) {
                return Err(taskchampion::Error::Server("pull failed".into()));
            }
            let found = s.versions.iter().find(|v| v.1 == parent).cloned();
            s.pulled += usize::from(found.is_some());
            Ok(found
                .map(|v| GetVersionResult::Version {
                    version_id: v.0,
                    parent_version_id: v.1,
                    history_segment: v.2.clone(),
                })
                .unwrap_or(GetVersionResult::NoSuchVersion))
        }
        async fn add_snapshot(&mut self, v: VersionId, snapshot: Snapshot) -> Result<()> {
            self.0.borrow_mut().snapshot = Some((v, snapshot));
            Ok(())
        }
        async fn get_snapshot(&mut self) -> Result<Option<(VersionId, Snapshot)>> {
            Ok(self.0.borrow().snapshot.clone())
        }
        async fn latest_version_id(&mut self) -> Result<VersionId> {
            Ok(self
                .0
                .borrow()
                .versions
                .last()
                .map(|v| v.0)
                .unwrap_or(Uuid::nil()))
        }
    }

    #[tokio::test]
    async fn failed_push_leaves_state_consistent_and_retry_converges() {
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut a = mem_store(TZ).await;
        let mut b = mem_store(TZ).await;
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        a.create_list("From A").await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        // B has a local change, so its sync pulls A's version and then pushes.
        b.create_list("From B").await.unwrap();
        let before = b.index().clone();
        shared.borrow_mut().fail_add = true;
        assert!(b.sync_with(&mut sb, false).await.is_err());
        // TaskChampion syncs in one transaction, so the failure rolls back;
        // the index must match storage either way.
        let all = b.replica.all_task_data().await.unwrap().len();
        // `all` also counts the meta record, which is in neither map.
        assert_eq!(b.index().tasks.len() + b.index().lists.len() + 1, all);
        assert_eq!(*b.index(), before);
        // Recovers once the server accepts pushes, and gets A's data.
        shared.borrow_mut().fail_add = false;
        let out = b.sync_with(&mut sb, false).await.unwrap();
        assert!(out.changed);
        let names: Vec<String> = crate::views::lists(
            b.index(),
            crate::test_support::today(),
            crate::test_support::now(),
        )
        .into_iter()
        .map(|l| l.name)
        .collect();
        assert!(names.contains(&"From A".to_string()), "{names:?}");
    }

    // ---- schema 3 migration and the newer-schema stop ----

    /// Schema 2 records as a 0.7 device stores them, committed as one command
    /// (with its undo point) onto `s`.
    async fn commit_legacy<S: taskchampion::storage::Storage>(
        s: &mut super::Store<S>,
        records: &[(Uuid, &[(&str, &str)])],
    ) {
        let mut ops = vec![Operation::UndoPoint];
        for (uuid, props) in records {
            let mut data = taskchampion::TaskData::create(*uuid, &mut ops);
            for (k, v) in *props {
                data.update(*k, Some(v.to_string()), &mut ops);
            }
        }
        s.replica.commit_operations(ops).await.unwrap();
    }

    fn legacy_meta() -> Vec<(&'static str, &'static str)> {
        use crate::keys::legacy;
        vec![
            ("status", crate::keys::STATUS_META),
            (legacy::KIND, legacy::KIND_META),
            (legacy::SCHEMA, "2"),
        ]
    }

    fn legacy_task(title: &str) -> Vec<(&'static str, String)> {
        use crate::keys::legacy;
        vec![
            ("description", title.to_string()),
            ("status", "pending".to_string()),
            ("entry", "1700000000".to_string()),
            // 2026-01-20 12:00 in New York, and the day.
            ("scheduled", "1768928400".to_string()),
            (legacy::ALLDAY, "2026-01-20".to_string()),
            (legacy::DETAILS, "notes".to_string()),
        ]
    }

    fn as_refs<'a>(v: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
        v.iter().map(|(k, v)| (*k, v.as_str())).collect()
    }

    fn has_legacy_key(data: &taskchampion::TaskData) -> bool {
        crate::keys::legacy::ALL.iter().any(|k| data.has(k))
    }

    const NY: chrono_tz::Tz = chrono_tz::America::New_York;

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn open_migrates_schema2_data_and_undo_cannot_undo_it() {
        use crate::keys::META_UUID;
        use crate::model::{TaskId, When};
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let (task, task_props) = (Uuid::from_u128(5), legacy_task("old"));
        {
            let mut s = super::Store::open_bare(open().await.unwrap(), NY)
                .await
                .unwrap();
            commit_legacy(
                &mut s,
                &[(META_UUID, &legacy_meta()), (task, &as_refs(&task_props))],
            )
            .await;
        }
        let mut s = super::Store::open(open().await.unwrap(), NY).await.unwrap();
        assert_eq!(s.index().meta.schema, 3);
        let t = s.index().task(TaskId(task)).unwrap().clone();
        assert_eq!(t.details, "notes");
        assert_eq!(
            t.when,
            Some(When::AllDay(
                chrono::NaiveDate::from_ymd_opt(2026, 1, 20).unwrap()
            ))
        );
        let data = s.load_data(task).await.unwrap().unwrap();
        assert_eq!(
            data.get("scheduled"),
            Some("1768885200"),
            "midnight in New York"
        );
        assert!(!has_legacy_key(&data));
        assert!(!has_legacy_key(
            &s.load_data(META_UUID).await.unwrap().unwrap()
        ));
        // The migration is not undoable, even right after a 0.7 command with an undo point.
        assert!(!s.undo().await.unwrap());
        assert!(!s.undo().await.unwrap());
        assert!(!has_legacy_key(&s.load_data(task).await.unwrap().unwrap()));
        assert_eq!(
            s.load_data(task)
                .await
                .unwrap()
                .unwrap()
                .get("velvet_details"),
            Some("notes")
        );
        // A command after it undoes alone.
        let id = s.create_list("Work").await.unwrap();
        assert!(s.undo().await.unwrap());
        assert!(s.index().lists.is_empty(), "{id:?}");
        assert!(!s.undo().await.unwrap());
        // Reopening finds nothing to do: no new operations.
        let n = s.replica.num_local_operations().await.unwrap();
        drop(s);
        let mut s = super::Store::open(open().await.unwrap(), NY).await.unwrap();
        assert_eq!(s.replica.num_local_operations().await.unwrap(), n);
    }

    #[tokio::test]
    async fn schema_1_legacy_data_is_still_rejected() {
        use crate::keys::{META_UUID, legacy};
        let mut b =
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), TZ)
                .await
                .unwrap();
        commit_legacy(
            &mut b,
            &[(
                META_UUID,
                &[
                    ("status", crate::keys::STATUS_META),
                    (legacy::KIND, legacy::KIND_META),
                    (legacy::SCHEMA, "1"),
                ],
            )],
        )
        .await;
        let err = b.ensure_schema().await.unwrap_err();
        assert!(
            matches!(&err, crate::error::VelvetError::Corrupt(m) if m == "schema 1 data: re-import"),
            "{err:?}"
        );
    }

    #[tokio::test]
    async fn late_schema2_data_from_sync_is_migrated() {
        use crate::keys::META_UUID;
        use crate::model::TaskId;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sn: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));

        // An old device (still on 0.7) writes schema 2 data and syncs it.
        let mut old =
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), NY)
                .await
                .unwrap();
        let first = legacy_task("first");
        commit_legacy(
            &mut old,
            &[
                (META_UUID, &legacy_meta()),
                (Uuid::from_u128(1), &as_refs(&first)),
            ],
        )
        .await;
        old.sync_with(&mut sb, false).await.unwrap();

        // (a) A new device creates its schema 3 settings at its first open,
        // then pulls the schema 2 data: that is migrated by the sync.
        let mut new = mem_store_in(NY).await;
        assert_eq!(new.index().meta.schema, 3);
        let out = new.sync_with(&mut sn, false).await.unwrap();
        assert!(out.changed);
        let data = new.load_data(Uuid::from_u128(1)).await.unwrap().unwrap();
        assert!(
            !has_legacy_key(&data),
            "{:?}",
            data.iter().collect::<Vec<_>>()
        );
        assert_eq!(data.get("scheduled"), Some("1768885200"));
        let meta = new.load_data(META_UUID).await.unwrap().unwrap();
        assert!(
            !has_legacy_key(&meta),
            "{:?}",
            meta.iter().collect::<Vec<_>>()
        );
        assert_eq!(meta.get("velvet_schema"), Some("3"));
        assert_eq!(new.index().meta.schema, 3);
        assert_eq!(
            new.index()
                .task(TaskId(Uuid::from_u128(1)))
                .unwrap()
                .details,
            "notes"
        );
        // Not undoable.
        assert!(!new.undo().await.unwrap());

        // (b) The old device writes another schema 2 record later; an
        // already migrated device migrates it at its next sync.
        let second = legacy_task("second");
        commit_legacy(&mut old, &[(Uuid::from_u128(2), &as_refs(&second))]).await;
        old.sync_with(&mut sb, false).await.unwrap();
        let mut a = mem_store_in(NY).await;
        a.sync_with(&mut sa, false).await.unwrap();
        let again = a.sync_with(&mut sa, false).await.unwrap();
        assert!(!again.changed);
        let third = legacy_task("third");
        commit_legacy(&mut old, &[(Uuid::from_u128(3), &as_refs(&third))]).await;
        old.sync_with(&mut sb, false).await.unwrap();
        assert!(a.sync_with(&mut sa, false).await.unwrap().changed);
        for n in [1, 2, 3] {
            let data = a.load_data(Uuid::from_u128(n)).await.unwrap().unwrap();
            assert!(
                !has_legacy_key(&data),
                "{n}: {:?}",
                data.iter().collect::<Vec<_>>()
            );
            assert_eq!(data.get("velvet_details"), Some("notes"));
        }
        // With nothing left to migrate, a sync writes nothing.
        let ops = a.replica.num_local_operations().await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        // (the first of these pushes what the migration wrote; the second adds nothing)
        assert_eq!(a.replica.num_local_operations().await.unwrap(), 0, "{ops}");
    }

    /// A migrating pass that goes through clears the failure the last one
    /// recorded.
    #[tokio::test]
    async fn a_migration_that_works_clears_the_last_error() {
        use crate::keys::META_UUID;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut s_old: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s_new: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut old =
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), NY)
                .await
                .unwrap();
        commit_legacy(
            &mut old,
            &[
                (META_UUID, &legacy_meta()),
                (Uuid::from_u128(1), &as_refs(&legacy_task("t"))),
            ],
        )
        .await;
        old.sync_with(&mut s_old, false).await.unwrap();
        let mut new = mem_store_in(NY).await;
        new.migration_error = Some("disk full".into());
        new.sync_with(&mut s_new, false).await.unwrap();
        let data = new.load_data(Uuid::from_u128(1)).await.unwrap().unwrap();
        assert!(!has_legacy_key(&data));
        assert_eq!(new.migration_error(), None);
    }

    async fn mem_store_in(
        tz: chrono_tz::Tz,
    ) -> super::Store<taskchampion::storage::inmemory::InMemoryStorage> {
        mem_store(tz).await
    }

    /// Every property the operations of `uuid` touched, with the latest
    /// timestamp of each.
    async fn stamps<S: taskchampion::storage::Storage>(
        replica: &mut taskchampion::Replica<S>,
        uuid: Uuid,
    ) -> std::collections::HashMap<String, chrono::DateTime<chrono::Utc>> {
        let mut out = std::collections::HashMap::new();
        for op in replica.get_task_operations(uuid).await.unwrap() {
            if let Operation::Update {
                property,
                timestamp,
                ..
            } = op
            {
                out.insert(property, timestamp);
            }
        }
        out
    }

    #[tokio::test]
    async fn stale_replica_adopts_migrated_data() {
        use crate::keys::META_UUID;
        use crate::model::{ListKey, TaskId, TaskPatch, TaskStatus, When};
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut s_old: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s_a: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s_b: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let day = chrono::NaiveDate::from_ymd_opt;

        // A 0.7 device's data, on the server.
        let (t_details, t_date, t_star, t_rep, list) = (
            Uuid::from_u128(1),
            Uuid::from_u128(2),
            Uuid::from_u128(3),
            Uuid::from_u128(4),
            Uuid::from_u128(5),
        );
        let base = |title: &str, extra: Vec<(&'static str, String)>| {
            let mut v = legacy_task(title);
            v.extend(extra);
            v
        };
        let p_details = base("details", vec![]);
        let p_date = base("date", vec![]);
        let p_star = base(
            "star",
            vec![
                ("tag_starred", String::new()),
                (crate::keys::legacy::STARRED_AT, "1700000100".into()),
            ],
        );
        let p_rep = base(
            "repeat",
            vec![
                (
                    crate::keys::legacy::REPEAT,
                    "FREQ=DAILY;INTERVAL=1;UNTIL=20270131;WKST=MO".into(),
                ),
                (crate::keys::legacy::REPEAT_COUNT, "2".into()),
            ],
        );
        let p_list = [
            ("status", crate::keys::STATUS_LIST.to_string()),
            (crate::keys::legacy::KIND, "list".to_string()),
            ("description", "Home".to_string()),
            (crate::keys::legacy::ORDER, "a".to_string()),
        ];
        let mut old =
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), NY)
                .await
                .unwrap();
        commit_legacy(
            &mut old,
            &[
                (META_UUID, &legacy_meta()),
                (t_details, &as_refs(&p_details)),
                (t_date, &as_refs(&p_date)),
                (t_star, &as_refs(&p_star)),
                (t_rep, &as_refs(&p_rep)),
                (list, &as_refs(&p_list)),
            ],
        )
        .await;
        old.sync_with(&mut s_old, false).await.unwrap();

        // B pulls that and goes offline, still schema 2 (a raw pull: no
        // migration). B is in another zone, so its migration differs from A's
        // in every date and repeat end: without the epoch stamp, B's later
        // timestamps would beat A's edits to those properties.
        let mut b = super::Store::open_bare(
            taskchampion::storage::inmemory::InMemoryStorage::new(),
            chrono_tz::Asia::Tokyo,
        )
        .await
        .unwrap();
        b.replica.sync(&mut s_b, false).await.unwrap();
        b.refresh().await.unwrap();
        assert_eq!(b.index().meta.schema, 2);

        // A migrates, edits and syncs.
        let mut a = mem_store_in(NY).await;
        a.sync_with(&mut s_a, false).await.unwrap();
        assert_eq!(a.index().meta.schema, 3);
        a.update_task(
            TaskId(t_details),
            TaskPatch {
                details: Some("edited on A".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        a.update_task(
            TaskId(t_date),
            TaskPatch {
                when: Some(Some(When::AllDay(day(2026, 2, 2).unwrap()))),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        a.rename_list(&ListKey::Named("Home".into()), "Renamed on A")
            .await
            .unwrap();
        a.update_task(
            TaskId(t_star),
            TaskPatch {
                starred: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let successor = a
            .complete(TaskId(t_rep))
            .await
            .unwrap()
            .expect("a successor");
        a.sync_with(&mut s_a, false).await.unwrap();

        // B opens (schema 2: migrates its copy at the epoch) and syncs.
        b.ensure_schema().await.unwrap();
        b.refresh().await.unwrap();
        for (uuid, data) in b.all_data().await.unwrap() {
            if uuid == META_UUID {
                continue;
            }
            assert!(!has_legacy_key(&data));
        }
        let t = stamps(&mut b.replica, t_details).await;
        assert_eq!(t["velvet_details"], chrono::DateTime::UNIX_EPOCH);
        b.sync_with(&mut s_b, false).await.unwrap();
        a.sync_with(&mut s_a, false).await.unwrap();

        for (who, s) in [("B", &mut b), ("A", &mut a)] {
            let ix = s.index();
            assert_eq!(
                ix.task(TaskId(t_details)).unwrap().details,
                "edited on A",
                "{who}"
            );
            assert_eq!(
                ix.task(TaskId(t_date)).unwrap().when,
                Some(When::AllDay(day(2026, 2, 2).unwrap())),
                "{who}"
            );
            assert!(ix.lists.values().any(|l| l.name == "Renamed on A"), "{who}");
            assert!(!ix.lists.values().any(|l| l.name == "Home"), "{who}");
            assert!(
                ix.task(TaskId(t_star)).unwrap().starred_at.is_none(),
                "{who}"
            );
            // The completed instance stays completed and no longer repeats;
            // exactly one open instance of the series remains.
            let done = ix.task(TaskId(t_rep)).unwrap();
            assert_eq!(done.status, TaskStatus::Completed, "{who}");
            assert!(done.iter.is_none() && done.iter_type.is_none(), "{who}");
            let open: Vec<_> = ix
                .tasks
                .values()
                .filter(|t| t.title == "repeat" && t.status == TaskStatus::Open)
                .collect();
            assert_eq!(open.len(), 1, "{who}");
            assert_eq!(open[0].id, successor);
            let data = s.load_data(t_rep).await.unwrap().unwrap();
            assert_ne!(data.get("status"), Some("iterative"), "{who}");
            assert_eq!(data.get("status"), Some("completed"), "{who}");
            assert!(!has_legacy_key(&data), "{who}");
        }
        // Both ended with the same records.
        let mut ra = a.export_all().await.unwrap();
        let mut rb = b.export_all().await.unwrap();
        ra.sort_by_key(|(u, _)| *u);
        rb.sort_by_key(|(u, _)| *u);
        assert_eq!(ra, rb);
    }

    /// A 0.7 replica's unsynced edits to renamed keys survive when another
    /// device migrated at the epoch first: B's own epoch pass stamps each new
    /// key with the time of the 0.7 edit to its legacy twin, so it beats the
    /// other device's epoch-stamped copy. A removal (an unstar) carries over
    /// the same way.
    #[tokio::test]
    async fn stale_replica_keeps_its_unsynced_07_edits() {
        use crate::keys::{META_UUID, legacy};
        use crate::model::TaskId;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut s_old: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s_a: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s_b: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let (t_details, t_star, t_kept) =
            (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let mut p_star = legacy_task("star");
        p_star.push(("tag_starred", String::new()));
        p_star.push((legacy::STARRED_AT, "1700000100".into()));
        let mut old =
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), NY)
                .await
                .unwrap();
        commit_legacy(
            &mut old,
            &[
                (META_UUID, &legacy_meta()),
                (t_details, &as_refs(&legacy_task("details"))),
                (t_star, &as_refs(&p_star)),
                (t_kept, &as_refs(&legacy_task("kept"))),
            ],
        )
        .await;
        old.sync_with(&mut s_old, false).await.unwrap();

        // Two 0.7 replicas pull it. B then edits offline, as 0.7 writes.
        let stale = || async {
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), NY)
                .await
                .unwrap()
        };
        let mut a = stale().await;
        a.replica.sync(&mut s_a, false).await.unwrap();
        let mut b = stale().await;
        b.replica.sync(&mut s_b, false).await.unwrap();
        let mut ops = vec![Operation::UndoPoint];
        let mut d = b.load_data(t_details).await.unwrap().unwrap();
        d.update(legacy::DETAILS, Some("edited on B".into()), &mut ops);
        let mut s = b.load_data(t_star).await.unwrap().unwrap();
        s.update("tag_starred", None, &mut ops);
        s.update(legacy::STARRED_AT, None, &mut ops);
        b.replica.commit_operations(ops).await.unwrap();
        b.refresh().await.unwrap();
        assert_eq!(b.index().meta.schema, 2);

        // A upgrades first: it migrates at the epoch and syncs.
        a.ensure_schema().await.unwrap();
        a.refresh().await.unwrap();
        a.sync_with(&mut s_a, false).await.unwrap();

        // B upgrades, then both sync.
        b.ensure_schema().await.unwrap();
        b.refresh().await.unwrap();
        b.sync_with(&mut s_b, false).await.unwrap();
        a.sync_with(&mut s_a, false).await.unwrap();

        for (who, s) in [("B", &mut b), ("A", &mut a)] {
            let ix = s.index();
            assert_eq!(
                ix.task(TaskId(t_details)).unwrap().details,
                "edited on B",
                "{who}"
            );
            assert!(
                ix.task(TaskId(t_star)).unwrap().starred_at.is_none(),
                "{who}"
            );
            assert_eq!(ix.task(TaskId(t_kept)).unwrap().details, "notes", "{who}");
            for uuid in [t_details, t_star, t_kept] {
                let data = s.load_data(uuid).await.unwrap().unwrap();
                assert!(!has_legacy_key(&data), "{who}");
            }
        }
        // What B didn't touch is still at the epoch. A replica without Velvet
        // keeps the operations it pulls.
        let mut raw =
            taskchampion::Replica::new(taskchampion::storage::inmemory::InMemoryStorage::new());
        raw.sync(&mut s_b, false).await.unwrap();
        let t = stamps(&mut raw, t_kept).await;
        assert_eq!(t["velvet_details"], chrono::DateTime::UNIX_EPOCH);
        let mut ra = a.export_all().await.unwrap();
        let mut rb = b.export_all().await.unwrap();
        ra.sort_by_key(|(u, _)| *u);
        rb.sort_by_key(|(u, _)| *u);
        assert_eq!(ra, rb);
    }

    /// On a tie, TaskChampion's `SyncOp::transform` keeps the server's
    /// operation (its first argument is the server's): two devices that both
    /// migrate at the epoch settle on the server's copy, and equal values
    /// conflict with nothing.
    #[tokio::test]
    async fn two_stale_replicas_migrating_at_the_epoch_agree() {
        use crate::keys::META_UUID;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut s0: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s1: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut s2: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut old =
            super::Store::open_bare(taskchampion::storage::inmemory::InMemoryStorage::new(), NY)
                .await
                .unwrap();
        let p = legacy_task("x");
        commit_legacy(
            &mut old,
            &[
                (META_UUID, &legacy_meta()),
                (Uuid::from_u128(1), &as_refs(&p)),
            ],
        )
        .await;
        old.sync_with(&mut s0, false).await.unwrap();
        let mut stale = Vec::new();
        for (tz, s) in [(NY, &mut s1), (chrono_tz::Asia::Tokyo, &mut s2)] {
            let mut b = super::Store::open_bare(
                taskchampion::storage::inmemory::InMemoryStorage::new(),
                tz,
            )
            .await
            .unwrap();
            b.replica.sync(s, false).await.unwrap();
            b.ensure_schema().await.unwrap();
            stale.push(b);
        }
        // The scheduled instant differs by device (each uses its own midnight);
        // the first to sync is adopted by the second.
        stale[0].sync_with(&mut s1, false).await.unwrap();
        stale[1].sync_with(&mut s2, false).await.unwrap();
        stale[0].sync_with(&mut s1, false).await.unwrap();
        let a = stale[0]
            .load_data(Uuid::from_u128(1))
            .await
            .unwrap()
            .unwrap();
        let b = stale[1]
            .load_data(Uuid::from_u128(1))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(a.get("scheduled"), b.get("scheduled"));
        assert_eq!(a.get("velvet_allday"), Some("2026-01-20"));
        assert!(!has_legacy_key(&a) && !has_legacy_key(&b));
    }

    #[tokio::test]
    #[cfg(feature = "native")]
    async fn newer_schema_stops() {
        use crate::error::VelvetError;
        use crate::keys::{META_UUID, SCHEMA};
        use crate::model::{ListKey, NewTask, TaskId};
        use taskchampion::SqliteStorage;
        use taskchampion::storage::AccessMode;
        let tmp = tempfile::tempdir().unwrap();
        let open = || SqliteStorage::new(tmp.path(), AccessMode::ReadWrite, true);
        let mut s = super::Store::open(open().await.unwrap(), TZ).await.unwrap();
        let id = s
            .add_task(NewTask {
                list: ListKey::MyTasks,
                parent: None,
                title: "kept".into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
                nag: None,
                priority: None,
                tags: vec![],
            })
            .await
            .unwrap();
        let mut ops = taskchampion::Operations::new();
        let mut data = s.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        data.update(SCHEMA, Some("4".to_string()), &mut ops);
        s.replica.commit_operations(ops).await.unwrap();
        drop(s);

        let err = super::Store::open(open().await.unwrap(), TZ)
            .await
            .err()
            .unwrap();
        assert_eq!(err, VelvetError::UpdateRequired);
        assert_eq!(err.to_string(), "Update Velvet to keep syncing");

        // Opened for reading, the tasks show and nothing writes.
        let mut s = super::Store::open_readable(open().await.unwrap(), TZ)
            .await
            .unwrap();
        assert!(s.needs_update());
        assert_eq!(s.index().task(id).map(|t| t.title.as_str()), Some("kept"));
        let refused = s.create_list("Work").await.unwrap_err();
        assert_eq!(refused, VelvetError::UpdateRequired);
        assert_eq!(s.undo().await.unwrap_err(), VelvetError::UpdateRequired);
        assert_eq!(
            s.complete(id).await.unwrap_err(),
            VelvetError::UpdateRequired
        );
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut server: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        assert_eq!(
            s.sync_with(&mut server, false).await.unwrap_err(),
            VelvetError::UpdateRequired
        );
        assert!(shared.borrow().versions.is_empty(), "nothing was uploaded");
        assert!(s.index().task(TaskId(id.0)).is_some());
    }

    #[tokio::test]
    async fn a_pull_of_newer_data_stops_this_device_after_that_sync() {
        use crate::error::VelvetError;
        use crate::keys::{META_UUID, SCHEMA};
        let shared = Rc::new(RefCell::new(Shared::default()));
        let mut sa: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut sb: Box<dyn Server> = Box::new(FakeServer(shared.clone()));
        let mut a = mem_store(TZ).await;
        a.create_list("Mine").await.unwrap();
        a.sync_with(&mut sa, false).await.unwrap();
        let mut b = mem_store(TZ).await;
        b.sync_with(&mut sb, false).await.unwrap();
        // B is a newer Velvet: it raises the schema and syncs.
        let mut ops = taskchampion::Operations::new();
        let mut data = b.replica.get_task_data(META_UUID).await.unwrap().unwrap();
        data.update(SCHEMA, Some("4".to_string()), &mut ops);
        b.replica.commit_operations(ops).await.unwrap();
        b.sync_with(&mut sb, false).await.unwrap_err();
        let mut b2 = b;
        let _ = &mut b2;
        // A learns of it at its next sync, which says so; from then on it only reads.
        assert_eq!(
            a.sync_with(&mut sa, false).await.unwrap_err(),
            VelvetError::UpdateRequired
        );
        assert!(a.needs_update());
        assert_eq!(
            a.create_list("More").await.unwrap_err(),
            VelvetError::UpdateRequired
        );
        assert_eq!(
            crate::views::lists(
                a.index(),
                crate::test_support::today(),
                crate::test_support::now()
            )
            .len(),
            2,
            "reads keep working"
        );
    }
}
