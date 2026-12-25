//! Key rotation's server sequence (the spec's "Key rotation"), shared by the
//! CLI, the web and Android. Each keeps its own prompts and storage:
//!
//! 1. [`prepare`]: syncs this device under the old key, reads the account's
//!    whole history into memory, `rotate/begin` (which write-blocks the old
//!    history), reads what other devices wrote before the block, then uploads
//!    all changes under a new key to the pending client id. Nothing is replaced
//!    unless all of it could be read. This device's replica isn't touched, so
//!    any failure leaves the old key and the session working; a failure after
//!    the begin drops the rotation (`rotate/abort`, best effort).
//! 2. The caller keeps the [`PendingKey`] somewhere that survives a crash
//!    and shows the new key's words.
//! 3. [`commit`]: `rotate/commit`. A failed commit may still have gone
//!    through (a lost reply) or be running on the server (a timeout): it is
//!    aborted first, which the server runs after any commit in flight, then
//!    `me` decides ([`pending_outcome`]).
//! 4. The caller makes the new key this device's and combines its replica
//!    with the new history (`JoinMode::Rejoin`), as every other device does.
//!    That has every change of the old one, so that nothing is lost or comes
//!    back ([`crate::restore`]).

use crate::account::{AccountApi, Http};
use crate::engine::Engine;
use crate::error::{Result, VelvetError};
use crate::key::{EncryptionKey, KeyFormat, parse_key};
use crate::restore::{self, History, Renewed};
use crate::store::Store;
use crate::sync::{Connection, Session, SyncConfig};
use serde::{Deserialize, Serialize};
use taskchampion::storage::inmemory::InMemoryStorage;
use taskchampion::{Operations, Server};
use uuid::Uuid;

/// A key rotation's new key, kept from before the commit until its outcome
/// is known. Serialized as `{client_id, old_client_id, key}` with the key's
/// 43-character raw string (the CLI's `encryption.key.pending`); any form
/// [`parse_key`] reads is accepted back. `Debug` hides the key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "PendingKeyFile", try_from = "PendingKeyFile")]
pub struct PendingKey {
    /// The client id the account moves to if the commit went through.
    pub client_id: Uuid,
    /// The client id before the rotation.
    pub old_client_id: Uuid,
    pub key: EncryptionKey,
}

impl std::fmt::Debug for PendingKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingKey")
            .field("client_id", &self.client_id)
            .field("old_client_id", &self.old_client_id)
            .field("key", &"<redacted>")
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct PendingKeyFile {
    client_id: Uuid,
    old_client_id: Uuid,
    key: String,
}

impl From<PendingKey> for PendingKeyFile {
    fn from(p: PendingKey) -> PendingKeyFile {
        PendingKeyFile {
            client_id: p.client_id,
            old_client_id: p.old_client_id,
            key: p.key.to_raw(),
        }
    }
}

impl TryFrom<PendingKeyFile> for PendingKey {
    type Error = VelvetError;

    /// The error names no part of the key ([`parse_key`]).
    fn try_from(f: PendingKeyFile) -> Result<PendingKey> {
        Ok(PendingKey {
            client_id: f.client_id,
            old_client_id: f.old_client_id,
            key: parse_key(&f.key)?.key,
        })
    }
}

/// What [`prepare`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub pending: PendingKey,
    /// A rotation left pending (begun here or elsewhere and never finished)
    /// blocked the first sync, and was dropped (`rotate/abort`).
    pub dropped_earlier: bool,
}

/// The step of [`prepare`] that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrepareStage {
    /// Syncing this device under the old key.
    Sync,
    /// Dropping a rotation left pending, which blocked the first sync.
    DropEarlier,
    /// Reading the account's history, before the begin.
    Read,
    /// `rotate/begin` (e.g. a wrong password).
    Begin,
    /// Reading again after the begin: what other devices wrote until then.
    ReadAfterBegin,
    /// The upload under the new key.
    Upload,
}

impl PrepareStage {
    /// Whether the rotation was begun before this step failed (so
    /// [`prepare`] tried to abort it).
    pub fn begun(self) -> bool {
        matches!(self, PrepareStage::ReadAfterBegin | PrepareStage::Upload)
    }
}

/// A failed [`prepare`]: nothing changed on this device. Displays as `error`.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepareError {
    pub stage: PrepareStage,
    pub error: VelvetError,
    /// After the begin ([`PrepareStage::begun`]): whether the best-effort
    /// `rotate/abort` went through, so the old key works everywhere again.
    /// Before it, always `false` (nothing to abort, none sent).
    pub aborted: bool,
    /// As [`Prepared::dropped_earlier`]; at [`PrepareStage::DropEarlier`]
    /// the drop was tried and failed.
    pub dropped_earlier: bool,
}

impl std::fmt::Display for PrepareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for PrepareError {}

impl From<PrepareError> for VelvetError {
    fn from(e: PrepareError) -> VelvetError {
        e.error
    }
}

const DAMAGED: &str = "A part of this account on the server is damaged, so its key can't be replaced. This device has all your tasks: you can delete the account and create it again.";

/// Reads what comes after `history`. A request that fails on the way is made
/// again: an account can take thousands.
async fn read_on(connection: &mut Connection, history: &mut History) -> Result<()> {
    let mut left = 2;
    loop {
        let server = connection.start_sync();
        match restore::fetch_more(server.as_mut(), history).await {
            Err(VelvetError::SyncUnreachable(_)) if left > 0 => left -= 1,
            out => return out,
        }
    }
}

/// Uploads `ops` to `server`, for an account that is empty and got its client id
/// in place of others.
pub(crate) async fn upload(
    mut ops: Operations,
    renewed: &[Renewed],
    server: &mut Box<dyn Server>,
) -> Result<()> {
    restore::note_renewed(&mut ops, renewed);
    let mut copy = Store::open_bare(InMemoryStorage::new(), chrono_tz::UTC).await?;
    copy.commit_as_is(ops).await?;
    copy.send_all(server).await
}

/// Uploads all that this device has to `cfg`'s account, which had the ids in
/// `before`.
pub(crate) async fn upload_own(engine: &Engine, before: &[Uuid], cfg: &SyncConfig) -> Result<()> {
    let all = engine.everything().await?;
    let renewed: Vec<_> = before.iter().map(|id| (*id, cfg.client_id)).collect();
    let mut new = Connection::open(cfg).await?;
    upload(all, &renewed, new.start_sync()).await
}

/// Starts a rotation and uploads the account's tasks under a new key to the
/// pending client id (step 1 of the module's sequence). `old` is this
/// device's session sync configuration under the old key; `api` is the
/// account API of the same server, which the upload goes to.
///
/// A rotation left pending (begun here or elsewhere and never finished)
/// blocks the first sync's writes (`RotationInProgress`): it is aborted with
/// `password`, the sync runs again, and [`Prepared::dropped_earlier`] says
/// so. A wrong password fails at [`PrepareStage::Begin`], before anything
/// is pending (`Account { code: "wrong_password" }`). Only a failure after
/// the begin sends `rotate/abort` ([`PrepareError::aborted`]).
pub async fn prepare<H: Http>(
    engine: &Engine,
    api: &AccountApi<H>,
    session: &Session,
    password: &str,
    old: &SyncConfig,
) -> std::result::Result<Prepared, PrepareError> {
    prepare_inner(engine, api, session, password, old, None).await
}

/// [`prepare`] that fails at the named step (tests): `"upload"`, after the
/// begin and the second pull.
#[cfg(all(test, feature = "native"))]
pub(crate) async fn prepare_failing_at<H: Http>(
    engine: &Engine,
    api: &AccountApi<H>,
    session: &Session,
    password: &str,
    old: &SyncConfig,
    at: &'static str,
) -> std::result::Result<Prepared, PrepareError> {
    prepare_inner(engine, api, session, password, old, Some(at)).await
}

async fn prepare_inner<H: Http>(
    engine: &Engine,
    api: &AccountApi<H>,
    session: &Session,
    password: &str,
    old: &SyncConfig,
    fail: Option<&'static str>,
) -> std::result::Result<Prepared, PrepareError> {
    let mut dropped_earlier = false;
    let failed = |stage, error, dropped_earlier| PrepareError {
        stage,
        error,
        aborted: false,
        dropped_earlier,
    };
    match engine.sync(old.clone()).await {
        Ok(_) => {}
        // A new rotation would replace a pending one anyway.
        Err(VelvetError::RotationInProgress) => {
            dropped_earlier = true;
            api.rotate_abort(session, password)
                .await
                .map_err(|e| failed(PrepareStage::DropEarlier, e, true))?;
            engine
                .sync(old.clone())
                .await
                .map_err(|e| failed(PrepareStage::Sync, e, true))?;
        }
        Err(e) => return Err(failed(PrepareStage::Sync, e, false)),
    }
    // Most of it before the begin, as nobody can write after that.
    let read = |e| {
        // The device just synced, so its key is right and trying again won't help.
        let e = match e {
            VelvetError::Corrupt(_) | VelvetError::WrongKey => {
                VelvetError::InvalidInput(DAMAGED.into())
            }
            e => e,
        };
        failed(PrepareStage::Read, e, dropped_earlier)
    };
    let mut connection = Connection::open(old).await.map_err(read)?;
    let mut history = History::default();
    read_on(&mut connection, &mut history).await.map_err(read)?;
    let pending = api
        .rotate_begin(session, password)
        .await
        .map_err(|e| failed(PrepareStage::Begin, e, dropped_earlier))?;
    let uploaded = async {
        read_on(&mut connection, &mut history)
            .await
            .map_err(|e| (PrepareStage::ReadAfterBegin, e))?;
        let up = |e| (PrepareStage::Upload, e);
        if fail == Some("upload") {
            return Err(up(VelvetError::Storage(
                "injected failure at upload".into(),
            )));
        }
        let key = EncryptionKey::generate();
        let cfg = SyncConfig::session(&api.server, session, pending, &key, KeyFormat::Raw, false);
        let mut new = Connection::open(&cfg).await.map_err(up)?;
        let renewed = [(old.client_id, pending)];
        upload(history.operations(), &renewed, new.start_sync())
            .await
            .map_err(up)?;
        Ok(key)
    }
    .await;
    match uploaded {
        Ok(key) => Ok(Prepared {
            pending: PendingKey {
                client_id: pending,
                old_client_id: old.client_id,
                key,
            },
            dropped_earlier,
        }),
        Err((stage, error)) => {
            // Best effort: the old key keeps working everywhere once it's
            // dropped; if not, the next rotation or abort drops it.
            let aborted = api.rotate_abort(session, password).await.is_ok();
            Err(PrepareError {
                stage,
                error,
                aborted,
                dropped_earlier,
            })
        }
    }
}

/// The server was restored from a backup that has the account under a client id
/// from before its key was replaced ([`Engine::knows_account`]). Puts it back
/// under this device's key (`cfg` has that key and that id): uploads all that
/// this device has, with the times it was changed at and what was deleted,
/// under a new client id, and moves the account there. The server's copy isn't
/// read, as only the old key opens it, and is older than the key; what other
/// devices added to it since, they put back themselves when they sign in again
/// ([`crate::restore`]).
///
/// `current` is the client id this device had the account under. Returns the
/// new one, for a join. This device isn't changed: whatever fails, signing in
/// again starts over or, if the answer to the commit was lost, finds it done.
pub async fn put_back<H: Http>(
    engine: &Engine,
    api: &AccountApi<H>,
    session: &Session,
    password: &str,
    cfg: &SyncConfig,
    current: Uuid,
) -> Result<(Uuid, KeyFormat)> {
    let old = cfg.client_id;
    let id = api.rotate_begin(session, password).await?;
    let new = SyncConfig {
        client_id: id,
        ..cfg.clone()
    };
    if let Err(e) = upload_own(engine, &[old, current], &new).await {
        // Refused when another device began to do the same meanwhile: an abort
        // would drop its upload.
        if !matches!(e, VelvetError::SyncRejected(_)) {
            let _ = api.rotate_abort(session, password).await;
        }
        return Err(e);
    }
    match commit_to(api, session, password, id, old).await {
        Committed::Done(format) => Ok((id, format)),
        Committed::Dropped(e) | Committed::Unknown(e) => Err(e),
    }
}

/// The [`VelvetError::InvalidInput`] message of a commit the server answered
/// with a client id this device didn't upload to ([`Committed::Unknown`]).
pub const OTHER_CLIENT_ID: &str =
    "the server moved the account to a client id this device didn't upload to";

/// Whether `e` is the [`OTHER_CLIENT_ID`] answer.
pub fn is_other_client_id(e: &VelvetError) -> bool {
    matches!(e, VelvetError::InvalidInput(m) if m == OTHER_CLIENT_ID)
}

/// What [`commit`] learned.
#[derive(Debug, Clone, PartialEq)]
pub enum Committed {
    /// The account is under the pending key now, in this format.
    Done(KeyFormat),
    /// It isn't and never will be: the old key stays. Holds the commit's error.
    Dropped(VelvetError),
    /// Not known yet: keep the pending key until [`pending_outcome`] can
    /// tell. Holds the commit's error, or [`OTHER_CLIENT_ID`].
    Unknown(VelvetError),
}

/// `rotate/commit` for `pending` (from [`prepare`]); after an error, aborts
/// (best effort) and asks `me` (see the module's sequence).
pub async fn commit<H: Http>(
    api: &AccountApi<H>,
    session: &Session,
    password: &str,
    pending: &PendingKey,
) -> Committed {
    let (id, old) = (pending.client_id, pending.old_client_id);
    commit_to(api, session, password, id, old).await
}

async fn commit_to<H: Http>(
    api: &AccountApi<H>,
    session: &Session,
    password: &str,
    pending: Uuid,
    old: Uuid,
) -> Committed {
    let e = match api.rotate_commit(session, password).await {
        Ok((id, format)) if id == pending => return Committed::Done(format),
        Ok(_) => return Committed::Unknown(VelvetError::InvalidInput(OTHER_CLIENT_ID.into())),
        Err(e) => e,
    };
    // Without a rotation of this device there is no commit in flight, and an
    // abort would drop another device's.
    let none = matches!(&e, VelvetError::Account { code, .. } if code == "no_rotation");
    let aborted = none || api.rotate_abort(session, password).await.is_ok();
    let me = api.me(session).await;
    let now = me.as_ref().ok().map(|m| m.client_id);
    match (pending_outcome(pending, old, aborted, now), me) {
        (PendingOutcome::Adopt, Ok(m)) => match KeyFormat::from_u8(m.key_format) {
            Ok(format) => Committed::Done(format),
            Err(bad) => Committed::Unknown(bad),
        },
        (PendingOutcome::Drop, _) => Committed::Dropped(e),
        _ => Committed::Unknown(e),
    }
}

/// What to do with a pending key, given the account's client id now (`me`,
/// `None` when it didn't answer) and whether `rotate/abort` succeeded just
/// before asking.
///
/// The server runs an abort after any commit still in flight (both take the
/// same lock), so after a successful abort `me` is final. Without one, the
/// old id may only mean that the commit hasn't landed yet: the key is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOutcome {
    /// The commit went through: the account is under the pending key.
    Adopt,
    /// It never will: the old id after an abort, or a third id (another
    /// rotation replaced this one, so its commit can't land any more).
    Drop,
    /// Not known yet.
    Keep,
}

pub fn pending_outcome(
    pending: Uuid,
    old: Uuid,
    aborted: bool,
    now: Option<Uuid>,
) -> PendingOutcome {
    match now {
        Some(id) if id == pending => PendingOutcome::Adopt,
        Some(id) if aborted || id != old => PendingOutcome::Drop,
        _ => PendingOutcome::Keep,
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::account::{HttpRequest, HttpResponse, ReqwestHttp};
    use crate::engine::Command;
    use crate::test_support::{Account, TEST_PASSWORD, VelvetServer, spawn_velvet_server};
    use crate::{ListKey, NewTask, TaskStatus};
    use std::cell::Cell;
    use std::collections::BTreeSet;

    fn api(a: &Account) -> AccountApi<ReqwestHttp> {
        AccountApi::new(a.server.clone(), ReqwestHttp::new().unwrap())
    }

    async fn add(e: &Engine, title: &str) {
        e.exec(Command::AddTask(NewTask {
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
        }))
        .await
        .unwrap();
    }

    fn titles(e: &Engine) -> BTreeSet<String> {
        e.snapshot()
            .tasks
            .values()
            .filter(|t| t.status != TaskStatus::Deleted)
            .map(|t| t.title.clone())
            .collect()
    }

    fn set(t: &[&str]) -> BTreeSet<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    async fn engine() -> Engine {
        Engine::open_in_memory(crate::engine::EngineConfig::local())
            .await
            .unwrap()
    }

    /// An account with tasks from two devices: the first device's engine
    /// (synced last, so it holds everything), and the second device.
    async fn two_devices(srv: &VelvetServer) -> (Account, Engine, Account, Engine) {
        let a = Account::new(srv).await;
        let ea = engine().await;
        add(&ea, "a").await;
        add(&ea, "b").await;
        ea.sync(a.config(false)).await.unwrap();
        let b = a.device().await;
        let eb = engine().await;
        eb.sync(b.config(false)).await.unwrap();
        add(&eb, "c").await;
        eb.sync(b.config(false)).await.unwrap();
        ea.sync(a.config(false)).await.unwrap();
        assert_eq!(titles(&ea), set(&["a", "b", "c"]));
        (a, ea, b, eb)
    }

    /// A fresh engine that pulls the account under `client_id` and `key`.
    async fn pulled(a: &Account, client_id: Uuid, key: &EncryptionKey) -> Engine {
        let f = engine().await;
        let cfg = SyncConfig::session(&a.server, &a.session, client_id, key, KeyFormat::Raw, false);
        f.sync(cfg).await.unwrap();
        f
    }

    #[tokio::test]
    async fn prepare_then_commit_replaces_the_key() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (a, ea, b, _eb) = two_devices(&srv).await;
        let api = api(&a);
        let prepared = prepare(&ea, &api, &a.session, TEST_PASSWORD, &a.config(false))
            .await
            .unwrap();
        assert!(!prepared.dropped_earlier);
        let pending = prepared.pending;
        assert_ne!(pending.client_id, a.client_id);
        assert_eq!(pending.old_client_id, a.client_id);
        assert_ne!(pending.key, a.key);
        match commit(&api, &a.session, TEST_PASSWORD, &pending).await {
            Committed::Done(KeyFormat::Raw) => {}
            other => panic!("{other:?}"),
        }
        let me = api.me(&a.session).await.unwrap();
        assert_eq!(me.client_id, pending.client_id);
        let f = pulled(&a, pending.client_id, &pending.key).await;
        assert_eq!(titles(&f), set(&["a", "b", "c"]));
        assert_eq!(
            api.me(&b.session).await.unwrap_err(),
            VelvetError::SignedOut
        );
    }

    #[tokio::test]
    async fn prepare_aborts_when_the_upload_fails() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (a, ea, _b, _eb) = two_devices(&srv).await;
        let api = recording(&a);
        let e = prepare_failing_at(
            &ea,
            &api,
            &a.session,
            TEST_PASSWORD,
            &a.config(false),
            "upload",
        )
        .await
        .unwrap_err();
        assert!(e.to_string().contains("injected"), "{e}");
        assert_eq!(e.stage, PrepareStage::Upload);
        assert!(e.aborted, "{e:?}");
        assert_eq!(api.http.aborts(), 1, "one abort, after the begin");
        assert_eq!(api.me(&a.session).await.unwrap().client_id, a.client_id);
        // The old key still syncs, writes included: nothing is pending.
        add(&ea, "d").await;
        ea.sync(a.config(false)).await.unwrap();
        let f = pulled(&a, a.client_id, &a.key).await;
        assert_eq!(titles(&f), set(&["a", "b", "c", "d"]));
        // A new rotation can begin.
        api.rotate_begin(&a.session, TEST_PASSWORD).await.unwrap();
        api.rotate_abort(&a.session, TEST_PASSWORD).await.unwrap();
    }

    #[tokio::test]
    async fn prepare_with_a_wrong_password_begins_nothing() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (a, ea, _b, _eb) = two_devices(&srv).await;
        let api = recording(&a);
        let e = prepare(&ea, &api, &a.session, "not the password", &a.config(false))
            .await
            .unwrap_err();
        assert!(
            matches!(&e.error, VelvetError::Account { code, .. } if code == "wrong_password"),
            "{e:?}"
        );
        assert_eq!(e.stage, PrepareStage::Begin);
        assert!(!e.aborted && !e.dropped_earlier);
        assert_eq!(api.http.aborts(), 0, "nothing was begun: no abort");
        add(&ea, "d").await;
        ea.sync(a.config(false)).await.unwrap();
        assert_eq!(api.me(&a.session).await.unwrap().client_id, a.client_id);
    }

    #[tokio::test]
    async fn prepare_after_an_unfinished_rotation_drops_it() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (a, ea, _b, _eb) = two_devices(&srv).await;
        let api = api(&a);
        // A rotation begun and never finished blocks the first sync's writes.
        api.rotate_begin(&a.session, TEST_PASSWORD).await.unwrap();
        add(&ea, "d").await;
        let prepared = prepare(&ea, &api, &a.session, TEST_PASSWORD, &a.config(false))
            .await
            .unwrap();
        assert!(prepared.dropped_earlier);
        let pending = prepared.pending;
        assert!(matches!(
            commit(&api, &a.session, TEST_PASSWORD, &pending).await,
            Committed::Done(KeyFormat::Raw)
        ));
        let f = pulled(&a, pending.client_id, &pending.key).await;
        assert_eq!(titles(&f), set(&["a", "b", "c", "d"]));
    }

    /// Passes everything on and counts the `rotate/abort` calls.
    struct Recording {
        inner: ReqwestHttp,
        seen: std::cell::RefCell<Vec<String>>,
    }

    impl Recording {
        fn aborts(&self) -> usize {
            let seen = self.seen.borrow();
            seen.iter().filter(|u| u.ends_with("rotate/abort")).count()
        }
    }

    #[async_trait::async_trait(?Send)]
    impl Http for Recording {
        async fn call(&self, req: HttpRequest) -> Result<HttpResponse> {
            self.seen.borrow_mut().push(req.url.clone());
            self.inner.call(req).await
        }
    }

    fn recording(a: &Account) -> AccountApi<Recording> {
        let http = Recording {
            inner: ReqwestHttp::new().unwrap(),
            seen: Default::default(),
        };
        AccountApi::new(a.server.clone(), http)
    }

    /// Fails one `rotate/commit` call: after passing it on (a lost reply),
    /// or instead of passing it on.
    struct LoseCommit {
        inner: ReqwestHttp,
        send_it: bool,
        done: Cell<bool>,
    }

    #[async_trait::async_trait(?Send)]
    impl Http for LoseCommit {
        async fn call(&self, req: HttpRequest) -> Result<HttpResponse> {
            if !req.url.ends_with("rotate/commit") || self.done.replace(true) {
                return self.inner.call(req).await;
            }
            if self.send_it {
                self.inner.call(req).await?;
            }
            Err(VelvetError::SyncUnreachable("connection reset".into()))
        }
    }

    fn losing(a: &Account, send_it: bool) -> AccountApi<LoseCommit> {
        let http = LoseCommit {
            inner: ReqwestHttp::new().unwrap(),
            send_it,
            done: Cell::new(false),
        };
        AccountApi::new(a.server.clone(), http)
    }

    #[tokio::test]
    async fn commit_after_a_lost_reply_is_done() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (a, ea, _b, _eb) = two_devices(&srv).await;
        let api = losing(&a, true);
        let pending = prepare(&ea, &api, &a.session, TEST_PASSWORD, &a.config(false))
            .await
            .unwrap()
            .pending;
        match commit(&api, &a.session, TEST_PASSWORD, &pending).await {
            Committed::Done(KeyFormat::Raw) => {}
            other => panic!("{other:?}"),
        }
        let f = pulled(&a, pending.client_id, &pending.key).await;
        assert_eq!(titles(&f), set(&["a", "b", "c"]));
    }

    #[tokio::test]
    async fn commit_that_never_reached_the_server_is_dropped() {
        let Some(srv) = spawn_velvet_server() else {
            return;
        };
        let (a, ea, _b, _eb) = two_devices(&srv).await;
        let api = losing(&a, false);
        let pending = prepare(&ea, &api, &a.session, TEST_PASSWORD, &a.config(false))
            .await
            .unwrap()
            .pending;
        match commit(&api, &a.session, TEST_PASSWORD, &pending).await {
            Committed::Dropped(VelvetError::SyncUnreachable(_)) => {}
            other => panic!("{other:?}"),
        }
        // Aborted: the old key keeps working, writes included.
        assert_eq!(api.me(&a.session).await.unwrap().client_id, a.client_id);
        add(&ea, "d").await;
        ea.sync(a.config(false)).await.unwrap();
    }

    #[test]
    fn pending_key_serializes_with_the_raw_key() {
        let key = EncryptionKey::generate();
        let p = PendingKey {
            client_id: Uuid::new_v4(),
            old_client_id: Uuid::new_v4(),
            key: key.clone(),
        };
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "client_id": p.client_id,
                "old_client_id": p.old_client_id,
                "key": key.to_raw(),
            })
        );
        let back: PendingKey = serde_json::from_value(v).unwrap();
        assert_eq!(back, p);
        assert!(!format!("{p:?}").contains(&key.to_raw()));
        let bad = serde_json::json!({
            "client_id": p.client_id,
            "old_client_id": p.old_client_id,
            "key": "not a key",
        });
        assert!(serde_json::from_value::<PendingKey>(bad).is_err());
    }

    #[test]
    fn a_pending_key_is_dropped_only_when_the_old_id_is_final() {
        let (pending, old, third) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        use PendingOutcome::*;
        for aborted in [false, true] {
            assert_eq!(pending_outcome(pending, old, aborted, Some(pending)), Adopt);
            assert_eq!(pending_outcome(pending, old, aborted, Some(third)), Drop);
            assert_eq!(pending_outcome(pending, old, aborted, None), Keep);
        }
        // The old id before an abort: a commit may still be running (it
        // waits for the server's lock), so the key stays.
        assert_eq!(pending_outcome(pending, old, false, Some(old)), Keep);
        // After an abort, which the server runs after any such commit, the
        // old id is final.
        assert_eq!(pending_outcome(pending, old, true, Some(old)), Drop);
    }
}
