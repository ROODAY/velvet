//! Sync configuration, server checks, and error mapping.

use crate::error::{Result, VelvetError};
use crate::key::{EncryptionKey, KeyFormat};
use serde::Serialize;
use taskchampion::server::{
    AddVersionResult, GetVersionResult, HistorySegment, Snapshot, SnapshotUrgency, VersionId,
};
use taskchampion::{Server, ServerConfig};
use uuid::Uuid;

#[derive(Clone, PartialEq)]
pub struct SyncConfig {
    pub url: String,
    pub client_id: Uuid,
    pub secret: Vec<u8>,
    pub avoid_snapshots: bool,
}

impl std::fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncConfig")
            .field("url", &redact(&self.url))
            .field("client_id", &self.client_id)
            .field("secret", &"<redacted>")
            .field("avoid_snapshots", &self.avoid_snapshots)
            .finish()
    }
}

impl SyncConfig {
    /// The configuration for syncing through a session: the URL is
    /// `<server>/s/<token>` and the secret is `key` in `format`.
    pub fn session(
        server: &ServerUrl,
        session: &Session,
        client_id: Uuid,
        key: &EncryptionKey,
        format: KeyFormat,
        avoid_snapshots: bool,
    ) -> SyncConfig {
        SyncConfig {
            url: session_url(server, session).as_str().to_string(),
            client_id,
            secret: key.secret(format),
            avoid_snapshots,
        }
    }
}

/// A session token: 43 base64url characters (32 random bytes, no padding).
/// It is a credential, so `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct Session(String);

impl Session {
    pub fn new(token: String) -> Result<Session> {
        let ok = token.len() == TOKEN_LEN && token.bytes().all(is_b64url);
        if ok {
            Ok(Session(token))
        } else {
            Err(VelvetError::InvalidInput(
                "invalid session token: expected 43 base64url characters".into(),
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session(<redacted>)")
    }
}

const TOKEN_LEN: usize = 43;

fn is_b64url(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// `<server>/s/<token>`, the base URL of a session's sync routes.
pub fn session_url(server: &ServerUrl, session: &Session) -> ServerUrl {
    ServerUrl(format!("{}/s/{}", server.as_str(), session.as_str()))
}

/// `url` without a trailing `/s/<token>` (43 base64url characters); any
/// other string comes back unchanged.
pub fn server_of(url: &str) -> String {
    if let Some((base, token)) = url.rsplit_once("/s/")
        && token.len() == TOKEN_LEN
        && token.bytes().all(is_b64url)
    {
        return base.to_string();
    }
    url.to_string()
}

/// `s` with every `/s/<segment>` (a segment ends at `/`, whitespace, a
/// bracket, a quote, `?`, `#` or the end) shown as `/s/<token>`. Applied to
/// every message built from a URL, since a session URL holds the token.
pub fn redact(s: &str) -> String {
    let end = |c: char| c == '/' || c.is_whitespace() || "()[]<>\"'`?#,;".contains(c);
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("/s/") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let n = tail.find(end).unwrap_or(tail.len());
        out.push_str("<token>");
        rest = &tail[n..];
    }
    out.push_str(rest);
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncOutcome {
    /// Whether the synced data differs from what was there before.
    pub changed: bool,
    /// Whether this device had changes of its own and they reached the
    /// server. Joins report `false`: they say only whether data changed.
    pub sent: bool,
    /// How many tasks and lists this device put back on a server that had lost
    /// them, or changes to them (see [`crate::store::Store::sync_own`]).
    pub put_back: usize,
}

/// A sync server's base URL: `http://` or `https://`, a non-empty host, no
/// query or fragment, no surrounding whitespace and no trailing slash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerUrl(String);

impl ServerUrl {
    pub fn parse(s: &str) -> Result<ServerUrl> {
        let bad = |m: &str| VelvetError::InvalidInput(format!("invalid server URL: {m}"));
        let url = s.trim().trim_end_matches('/');
        let Some((scheme, rest)) = url.split_once("://") else {
            return Err(bad("must start with http:// or https://"));
        };
        if scheme != "http" && scheme != "https" {
            return Err(bad("must start with http:// or https://"));
        }
        let host = rest.split(['/', '?', '#']).next().unwrap_or("");
        if host.is_empty() {
            return Err(bad("no host"));
        }
        if rest.contains(['?', '#']) {
            return Err(bad("no query or fragment"));
        }
        Ok(ServerUrl(url.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ServerUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a server answers for an account, without its secret ([`probe`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(
    feature = "ts",
    derive(ts_rs::TS),
    ts(export, rename_all = "snake_case")
)]
pub enum ServerProbe {
    /// A sync server that holds data for this account.
    HasData,
    /// A sync server with no data for this account: an empty account or one it
    /// does not know (the sync server cannot tell these apart).
    NoData,
    /// A sync server that refuses this account (an `--allow-client-id` list).
    Refused,
    /// Something answered, but not a sync server (for example an HTML page).
    NotASyncServer,
    /// No answer: a network, DNS or TLS failure.
    Unreachable,
}

/// Asks the server at `server` what it holds for `client_id`, without the
/// secret: TaskChampion's own read of the first version's child
/// (`GET <url>/v1/client/get-child-version/<nil>`), which uploads nothing.
/// It is made with a throwaway secret, so a version the server returns
/// cannot be decrypted: that failure is what "has data" looks like. So is
/// `410 Gone`, which taskchampion-sync-server 0.7.1 answers for the nil
/// parent once the account's early versions are dropped (or its history
/// starts at a parent it never saw). `404` is no data, so a site that 404s
/// everywhere looks like a server without the account.
pub async fn probe(server: &ServerUrl, client_id: Uuid) -> ServerProbe {
    use taskchampion::server::GetVersionResult;
    let made = ServerConfig::Remote {
        url: server.as_str().to_string(),
        client_id,
        encryption_secret: vec![0u8; 32],
    }
    .into_server()
    .await;
    let mut tc = match made {
        Ok(s) => s,
        Err(_) => return ServerProbe::NotASyncServer,
    };
    match tc.get_child_version(Uuid::nil()).await {
        Ok(GetVersionResult::NoSuchVersion) => ServerProbe::NoData,
        Ok(GetVersionResult::Version { .. }) => ServerProbe::HasData,
        Err(e) => probe_error(&e),
    }
}

fn probe_error(e: &taskchampion::Error) -> ServerProbe {
    use taskchampion::Error;
    match e {
        Error::Server(s) => match http_status(s) {
            Some(401 | 403) => ServerProbe::Refused,
            Some(410) => ServerProbe::HasData,
            Some(_) => ServerProbe::NotASyncServer,
            None if s.starts_with("error sending request") => ServerProbe::Unreachable,
            None => ServerProbe::NotASyncServer,
        },
        Error::Other(a) => {
            // A version with the version headers and content type, which the
            // throwaway secret cannot open. Missing or bad headers are not a
            // sync server.
            let root = a.chain().last().map(|c| c.to_string()).unwrap_or_default();
            if root.starts_with("error while unsealing") {
                ServerProbe::HasData
            } else {
                ServerProbe::NotASyncServer
            }
        }
        _ => ServerProbe::NotASyncServer,
    }
}

/// The route [`check_moved_session`] asks for: the same read as [`probe`].
#[cfg(feature = "native")]
const MOVE_ROUTE: &str = "/v1/client/get-child-version/00000000-0000-0000-0000-000000000000";

/// Whether the server at `server` has moved, and where to. A moved server's
/// old address answers every request with a redirect to the same path on the
/// new base. This makes one request to `<server>/s/<token>` + [`MOVE_ROUTE`]
/// without following redirects, and returns the new base only when:
/// - the answer is a `301` or `308` whose `Location` ends with
///   `/s/<token>` + [`MOVE_ROUTE`] (the token moved with the database; the
///   new base is `Location` minus that);
/// - the scheme is kept or upgraded (`https` to `http` is refused);
/// - [`probe`] at the new session URL reports [`ServerProbe::HasData`] for
///   `client_id`.
///
/// Any other answer is `Ok(None)`, and so is no answer at all (network, DNS
/// or TLS failure): an old address that can't be reached has not said it
/// moved. Callers that must know whether the question was answered, to decide
/// when to ask again, rely on the sync that follows failing as unreachable.
#[cfg(feature = "native")]
pub async fn check_moved_session(
    server: &ServerUrl,
    session: &Session,
    client_id: Uuid,
) -> Result<Option<ServerUrl>> {
    let url = session_url(server, session);
    let suffix = format!("/s/{}", session.as_str());
    check_moved_at(server, url.as_str(), &suffix, client_id).await
}

/// `from` is where the request goes; `suffix` is what follows the base in
/// both `from` and the expected `Location`, before [`MOVE_ROUTE`].
#[cfg(feature = "native")]
async fn check_moved_at(
    server: &ServerUrl,
    from: &str,
    suffix: &str,
    client_id: Uuid,
) -> Result<Option<ServerUrl>> {
    use std::time::Duration;
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| VelvetError::Storage(redact(&e.to_string())))?;
    let Ok(resp) = client
        .get(format!("{from}{MOVE_ROUTE}"))
        .header("X-Client-Id", client_id.to_string())
        .send()
        .await
    else {
        return Ok(None);
    };
    let location = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok());
    let Some(new) = moved_base(server, resp.status().as_u16(), location, suffix) else {
        return Ok(None);
    };
    let probed = ServerUrl(format!("{}{suffix}", new.as_str()));
    Ok((probe(&probed, client_id).await == ServerProbe::HasData).then_some(new))
}

/// The new base a redirect points at, by [`check_moved_session`]'s rules,
/// before the probe. `suffix` is what `Location` must carry between the new
/// base and [`MOVE_ROUTE`]: the session's `/s/<token>` (the base-only rules'
/// tests pass `""`).
#[cfg(feature = "native")]
fn moved_base(
    old: &ServerUrl,
    status: u16,
    location: Option<&str>,
    suffix: &str,
) -> Option<ServerUrl> {
    if !matches!(status, 301 | 308) {
        return None;
    }
    let base = location?.strip_suffix(MOVE_ROUTE)?.strip_suffix(suffix)?;
    let new = ServerUrl::parse(base).ok()?;
    let downgrade = old.as_str().starts_with("https://") && new.as_str().starts_with("http://");
    (!downgrade && new != *old).then_some(new)
}

/// What [`check_key`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheck {
    /// The account has data and the key decrypts it.
    Unlocks,
    /// The account has no data, so any key fits.
    NoData,
}

/// Whether `cfg`'s key opens the account's data, without uploading anything.
/// It reads the nil version's child through TaskChampion's remote server: a
/// version (it decrypted) is [`KeyCheck::Unlocks`], a decrypt failure is
/// [`VelvetError::WrongKey`]. With no such version (`NoSuchVersion`, or the
/// `410` of a history that starts elsewhere) the latest snapshot decides:
/// one that decrypts unlocks, one that doesn't is the wrong key, none is
/// [`KeyCheck::NoData`]. Other errors are [`map_sync_error`]'s.
pub async fn check_key(cfg: &SyncConfig) -> Result<KeyCheck> {
    let mut server = raw_server(cfg).await?;
    check_key_on(server.as_mut()).await
}

async fn check_key_on(server: &mut dyn Server) -> Result<KeyCheck> {
    match server.get_child_version(Uuid::nil()).await {
        Ok(GetVersionResult::Version { .. }) => return Ok(KeyCheck::Unlocks),
        Ok(GetVersionResult::NoSuchVersion) => {}
        Err(e) if is_gone(&e) => {
            if server.get_snapshot().await.map_err(key_error)?.is_some() {
                return Ok(KeyCheck::Unlocks);
            }
            // Only the end of a history: its first version tells.
            return match server.get_child_version(FIRST_VERSION).await {
                Ok(GetVersionResult::Version { .. }) => Ok(KeyCheck::Unlocks),
                Ok(GetVersionResult::NoSuchVersion) => Ok(KeyCheck::NoData),
                Err(e) if is_gone(&e) => Ok(KeyCheck::NoData),
                Err(e) => Err(key_error(e)),
            };
        }
        Err(e) => return Err(key_error(e)),
    }
    match server.get_snapshot().await {
        Ok(Some(_)) => Ok(KeyCheck::Unlocks),
        Ok(None) => Ok(KeyCheck::NoData),
        Err(e) => Err(key_error(e)),
    }
}

/// [`VelvetError::WrongKey`] for a decrypt failure, else [`map_sync_error`].
fn key_error(e: taskchampion::Error) -> VelvetError {
    if let taskchampion::Error::Other(a) = &e {
        let root = a.chain().last().map(|c| c.to_string()).unwrap_or_default();
        if root.starts_with("error while unsealing") {
            return VelvetError::WrongKey;
        }
    }
    map_sync_error(e)
}

/// `cfg`'s sync server behind the [`GuardedServer`] check, for one sync.
pub(crate) async fn connect(cfg: &SyncConfig) -> Result<Box<dyn Server>> {
    Ok(Connection::open(cfg).await?.server)
}

/// The server every sync goes through: a config's sync server behind the
/// [`GuardedServer`] check. Making one derives the encryption key, which is
/// slow on purpose, so the store keeps it for its next sync.
pub(crate) struct Connection {
    cfg: SyncConfig,
    server: Box<dyn Server>,
    guard: Guard,
}

impl Connection {
    pub(crate) async fn open(cfg: &SyncConfig) -> Result<Connection> {
        Ok(Connection::over(cfg, raw_server(cfg).await?))
    }

    fn over(cfg: &SyncConfig, raw: Box<dyn Server>) -> Connection {
        let guarded = GuardedServer::new(raw);
        Connection {
            cfg: cfg.clone(),
            guard: guarded.guard.clone(),
            server: Box::new(guarded),
        }
    }

    /// Whether this is a connection for `cfg`: the same server, session,
    /// account and key.
    pub(crate) fn is_for(&self, cfg: &SyncConfig) -> bool {
        self.cfg == *cfg
    }

    /// The server for one sync. What the guard knew from the last one is
    /// forgotten: the account may be gone since.
    pub(crate) fn start_sync(&mut self) -> &mut Box<dyn Server> {
        *self.guard.lock().unwrap_or_else(|e| e.into_inner()) = GuardState::default();
        &mut self.server
    }

    /// The first version this sync uploaded with the nil parent (a replica's
    /// first upload to this server). It is noted as soon as the server
    /// accepts it, so it is known even when the sync fails afterwards.
    pub(crate) fn first_upload(&self) -> Option<VersionId> {
        let guard = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        guard.first_upload
    }

    /// Stays the same as long as this connection lives.
    #[cfg(test)]
    pub(crate) fn id(&self) -> Guard {
        self.guard.clone()
    }
}

/// What a [`GuardedServer`] knows about the sync it is in.
#[derive(Default)]
pub(crate) struct GuardState {
    /// Whether this sync already passed the check.
    checked: bool,
    /// Whether it asked for a version yet.
    started: bool,
    /// See [`Connection::first_upload`].
    first_upload: Option<VersionId>,
}

type Guard = std::sync::Arc<std::sync::Mutex<GuardState>>;

async fn raw_server(cfg: &SyncConfig) -> Result<Box<dyn Server>> {
    ServerConfig::Remote {
        url: cfg.url.clone(),
        client_id: cfg.client_id,
        encryption_secret: cfg.secret.clone(),
    }
    .into_server()
    .await
    .map_err(map_sync_error)
}

/// The id of the account's first version on `cfg`'s server (the nil
/// version's child), or `None` when it has none.
pub(crate) async fn first_version(cfg: &SyncConfig) -> Result<Option<VersionId>> {
    let mut server = raw_server(cfg).await?;
    match server.get_child_version(Uuid::nil()).await {
        Ok(GetVersionResult::Version { version_id, .. }) => Ok(Some(version_id)),
        Ok(GetVersionResult::NoSuchVersion) => Ok(None),
        Err(e) => Err(map_sync_error(e)),
    }
}

/// Why an upload to a server that answered `probe` with anything but
/// [`ServerProbe::NoData`] is refused, as the error its answer means.
pub(crate) fn upload_refusal(probe: ServerProbe) -> VelvetError {
    match probe {
        ServerProbe::Unreachable => {
            VelvetError::SyncUnreachable("couldn't reach that address".into())
        }
        ServerProbe::Refused => {
            VelvetError::SyncRejected("this server refuses your account".into())
        }
        ServerProbe::NotASyncServer => VelvetError::InvalidInput("not a sync server".into()),
        ServerProbe::HasData | ServerProbe::NoData => VelvetError::InvalidInput(
            "this server already has data for your account; use join instead".into(),
        ),
    }
}

/// Refuses to upload a history that continues one the server doesn't have.
///
/// taskchampion-sync-server 0.7.1 creates an unknown account on its first
/// `add-version` and accepts any parent while the account has no versions.
/// So a replica that synced before, pointed at a server without the account,
/// would upload its recent changes chained to a parent the server never saw.
/// No Velvet replica could then join the account there: they all replay from
/// the nil version, and the server answers `410` for it.
///
/// Before the first `add_version` with a non-nil parent in a sync, this asks
/// for the nil version's child. Only an answer that shows the account's
/// history lets the upload go ahead: a version, or the `410` of an account
/// whose history starts elsewhere (the server's own answer then decides).
/// `NoSuchVersion` (no versions for the account) stops the sync with
/// [`NoAccount`], mapped to [`VelvetError::UnknownAccount`], and any other
/// failure (offline, a timeout, a `5xx`) stops it with that error; nothing
/// is uploaded and the next upload asks again.
///
/// A sync of a replica that synced before starts by asking for the server's
/// latest version. If that is the replica's own, there is nothing to pull, and
/// nothing else is asked; an answer without one means that the account's synced
/// copy is gone, which `get-child-version` doesn't tell from "nothing new".
struct GuardedServer {
    inner: Box<dyn Server>,
    guard: Guard,
}

impl GuardedServer {
    fn new(inner: Box<dyn Server>) -> GuardedServer {
        GuardedServer {
            inner,
            guard: Guard::default(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, GuardState> {
        self.guard.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The guard's refusal (see [`GuardedServer`]).
#[derive(Debug, thiserror::Error)]
#[error("this server has no versions for this account")]
struct NoAccount;

/// The server has only the end of the account's history, and this device can't
/// fill in the rest.
#[derive(Debug, thiserror::Error)]
#[error("{INCOMPLETE}")]
struct Incomplete;

pub const INCOMPLETE: &str =
    "The server doesn't have all your tasks yet. Sync the device you used last, then try again.";

/// Whether `e` says [`INCOMPLETE`] (a `HistoryMismatch`).
pub fn is_incomplete(e: &VelvetError) -> bool {
    matches!(e, VelvetError::HistoryMismatch(m) if m.contains(INCOMPLETE))
}

type TcResult<T> = std::result::Result<T, taskchampion::Error>;

#[async_trait::async_trait(?Send)]
impl Server for GuardedServer {
    async fn add_version(
        &mut self,
        parent_version_id: VersionId,
        history_segment: HistorySegment,
    ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
        if !parent_version_id.is_nil() && !self.state().checked {
            match self.inner.get_child_version(Uuid::nil()).await {
                Ok(GetVersionResult::Version { .. }) => {}
                Err(taskchampion::Error::Server(s)) if http_status(&s) == Some(410) => {}
                Ok(GetVersionResult::NoSuchVersion) => {
                    return Err(taskchampion::Error::Other(NoAccount.into()));
                }
                Err(e) => return Err(e),
            }
            self.state().checked = true;
        }
        let out = self
            .inner
            .add_version(parent_version_id, history_segment)
            .await;
        if parent_version_id.is_nil()
            && let Ok((AddVersionResult::Ok(id), _)) = &out
        {
            self.state().first_upload.get_or_insert(*id);
        }
        out
    }

    async fn get_child_version(
        &mut self,
        parent_version_id: VersionId,
    ) -> TcResult<GetVersionResult> {
        let started = std::mem::replace(&mut self.state().started, true);
        if !started && !parent_version_id.is_nil() {
            match self.inner.latest_version_id().await {
                Ok(v) if v.is_nil() => {
                    return Err(taskchampion::Error::Other(NoAccount.into()));
                }
                Ok(v) => {
                    self.state().checked = true;
                    if v == parent_version_id {
                        return Ok(GetVersionResult::NoSuchVersion);
                    }
                }
                // A server without that route.
                Err(taskchampion::Error::ServerUnimplemented) => {}
                Err(e) if is_gone(&e) => {
                    return Err(taskchampion::Error::Other(Incomplete.into()));
                }
                Err(e) => return Err(e),
            }
        }
        match self.inner.get_child_version(parent_version_id).await {
            // Asked for by a device with nothing, and there is no snapshot.
            Err(e) if parent_version_id.is_nil() && is_gone(&e) => {
                Err(taskchampion::Error::Other(Incomplete.into()))
            }
            got => got,
        }
    }

    async fn add_snapshot(&mut self, version_id: VersionId, snapshot: Snapshot) -> TcResult<()> {
        self.inner.add_snapshot(version_id, snapshot).await
    }

    async fn get_snapshot(&mut self) -> TcResult<Option<(VersionId, Snapshot)>> {
        self.inner.get_snapshot().await
    }

    async fn latest_version_id(&mut self) -> TcResult<VersionId> {
        self.inner.latest_version_id().await
    }
}

/// Asked for as a parent, this is the first version there is, on Velvet's
/// server: the start of the history may be missing, when Taskwarrior went on
/// after the server's copy was gone.
pub(crate) const FIRST_VERSION: VersionId = Uuid::max();

/// Whether `e` is the `410` of a version the server doesn't know.
pub(crate) fn is_gone(e: &taskchampion::Error) -> bool {
    match e {
        taskchampion::Error::Server(s) => http_status(s) == Some(410),
        taskchampion::Error::Other(a) => a.chain().any(|c| c.is::<Incomplete>()),
        _ => false,
    }
}

#[cfg(test)]
pub(crate) fn guarded(raw: Box<dyn Server>) -> Box<dyn Server> {
    Box::new(GuardedServer::new(raw))
}

/// Lends a server to a sync that is only to send: it fails when there is
/// anything to pull.
pub(crate) struct Strict(std::rc::Rc<StrictState>);

struct StrictState {
    inner: futures::lock::Mutex<Box<dyn Server>>,
    moved: std::cell::Cell<bool>,
}

struct StrictServer(std::rc::Rc<StrictState>);

impl Strict {
    /// Takes `server`, until [`Strict::give_back`].
    pub(crate) fn new(server: &mut Box<dyn Server>) -> Strict {
        let inner = std::mem::replace(server, Box::new(NoServer));
        Strict(std::rc::Rc::new(StrictState {
            inner: futures::lock::Mutex::new(inner),
            moved: std::cell::Cell::new(false),
        }))
    }

    pub(crate) fn server(&self) -> Box<dyn Server> {
        Box::new(StrictServer(self.0.clone()))
    }

    /// Returns whether there was something to pull.
    pub(crate) fn give_back(self, server: &mut Box<dyn Server>) -> bool {
        if let Some(mut inner) = self.0.inner.try_lock() {
            std::mem::swap(&mut *inner, server);
        }
        self.0.moved.get()
    }
}

impl StrictState {
    fn moved(&self) -> taskchampion::Error {
        self.moved.set(true);
        taskchampion::Error::Server("the server has something new".into())
    }
}

#[async_trait::async_trait(?Send)]
impl Server for StrictServer {
    async fn add_version(
        &mut self,
        parent: VersionId,
        segment: HistorySegment,
    ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
        match self
            .0
            .inner
            .lock()
            .await
            .add_version(parent, segment)
            .await?
        {
            (AddVersionResult::ExpectedParentVersion(_), _) => Err(self.0.moved()),
            ok => Ok(ok),
        }
    }

    async fn get_child_version(&mut self, parent: VersionId) -> TcResult<GetVersionResult> {
        match self.0.inner.lock().await.get_child_version(parent).await? {
            GetVersionResult::Version { .. } => Err(self.0.moved()),
            none => Ok(none),
        }
    }

    async fn add_snapshot(&mut self, version: VersionId, snapshot: Snapshot) -> TcResult<()> {
        self.0
            .inner
            .lock()
            .await
            .add_snapshot(version, snapshot)
            .await
    }

    async fn get_snapshot(&mut self) -> TcResult<Option<(VersionId, Snapshot)>> {
        self.0.inner.lock().await.get_snapshot().await
    }

    async fn latest_version_id(&mut self) -> TcResult<VersionId> {
        self.0.inner.lock().await.latest_version_id().await
    }
}

/// In place of a server that is lent.
struct NoServer;

#[async_trait::async_trait(?Send)]
impl Server for NoServer {
    async fn add_version(
        &mut self,
        _: VersionId,
        _: HistorySegment,
    ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
        Err(taskchampion::Error::ServerUnimplemented)
    }
    async fn get_child_version(&mut self, _: VersionId) -> TcResult<GetVersionResult> {
        Err(taskchampion::Error::ServerUnimplemented)
    }
    async fn add_snapshot(&mut self, _: VersionId, _: Snapshot) -> TcResult<()> {
        Err(taskchampion::Error::ServerUnimplemented)
    }
    async fn get_snapshot(&mut self) -> TcResult<Option<(VersionId, Snapshot)>> {
        Err(taskchampion::Error::ServerUnimplemented)
    }
    async fn latest_version_id(&mut self) -> TcResult<VersionId> {
        Err(taskchampion::Error::ServerUnimplemented)
    }
}

/// Maps a TaskChampion error from a sync call onto a typed error. The
/// message (including the anyhow cause chain) is kept in the result, with
/// any session token in it redacted ([`redact`]).
///
/// TaskChampion flattens HTTP failures into `Error::Server(String)` before we
/// see them, so the type is gone. We therefore match only on the fixed prefix
/// or suffix of those messages, never on text that can contain the user's URL
/// (`"<url> responded with <code> <reason>"`, `"error sending request ..."`).
pub(crate) fn map_sync_error(e: taskchampion::Error) -> VelvetError {
    // Classify the original text, then keep only the redacted one.
    let kind = classify(&e);
    let msg = redact(&format!("{e:#}"));
    match kind {
        Kind::SignedOut => VelvetError::SignedOut,
        Kind::Rotation => VelvetError::RotationInProgress,
        Kind::Unreachable => VelvetError::SyncUnreachable(msg),
        Kind::Rejected => VelvetError::SyncRejected(msg),
        Kind::UnknownAccount => VelvetError::UnknownAccount(msg),
        Kind::HistoryMismatch => VelvetError::HistoryMismatch(msg),
        Kind::Invalid => VelvetError::InvalidInput(msg),
        Kind::Other => VelvetError::Storage(msg),
    }
}

enum Kind {
    SignedOut,
    Rotation,
    Unreachable,
    Rejected,
    UnknownAccount,
    HistoryMismatch,
    Invalid,
    Other,
}

fn classify(e: &taskchampion::Error) -> Kind {
    use taskchampion::Error;
    match e {
        // `OutOfSync` means the server's version chain lost this replica's
        // base, which a retry does not fix. The join rebuild is what
        // avoids it when switching accounts.
        Error::OutOfSync => Kind::HistoryMismatch,
        Error::ServerUnimplemented => Kind::Rejected,
        Error::Server(s) => {
            if s.starts_with("Could not parse ") {
                Kind::Invalid
            } else if let Some(code) = http_status(s) {
                match code {
                    401 if on_session_route(s) => Kind::SignedOut,
                    423 if client_route(s).is_some() => Kind::Rotation,
                    401 | 403 => Kind::Rejected,
                    404 if client_route(s).is_some() => Kind::UnknownAccount,
                    // The server has versions for this account, but none
                    // after this replica's base: another history.
                    410 if client_route(s) == Some("get-child-version") => Kind::HistoryMismatch,
                    404 | 429 | 500..=599 => Kind::Unreachable,
                    _ => Kind::Other,
                }
            } else if s.starts_with("error sending request") {
                // Connection, DNS, TLS or timeout failure.
                Kind::Unreachable
            } else {
                Kind::Other
            }
        }
        Error::Other(a) => {
            if a.chain().any(|c| c.is::<NoAccount>()) {
                return Kind::UnknownAccount;
            }
            if a.chain().any(|c| c.is::<Incomplete>()) {
                return Kind::HistoryMismatch;
            }
            // `Replica::sync` wraps the underlying error with context, so look
            // for a TaskChampion error inside the chain first.
            if let Some(inner) = a
                .chain()
                .find_map(|c| c.downcast_ref::<taskchampion::Error>())
            {
                return classify(inner);
            }
            // Wrong secret: authenticated decryption fails. Look only at the
            // innermost cause, which is TaskChampion's fixed message.
            let root = a.chain().last().map(|c| c.to_string()).unwrap_or_default();
            if root.starts_with("error while unsealing") {
                Kind::Rejected
            } else {
                Kind::Other
            }
        }
        _ => Kind::Other,
    }
}

/// The sync protocol's client route that `"<url> responded with ..."` names,
/// if any (`"add-version"`, `"get-child-version"`, ...). TaskChampion appends
/// the route to the server URL, so only the end of `<url>` is looked at.
fn client_route(s: &str) -> Option<&str> {
    let (url, _) = s.rsplit_once(" responded with ")?;
    let (_, route) = url.rsplit_once("/v1/client/")?;
    let (name, arg) = route.split_once('/').unwrap_or((route, ""));
    let ok = match name {
        "add-version" | "get-child-version" | "add-snapshot" => Uuid::parse_str(arg).is_ok(),
        "snapshot" | "latest-version-id" => arg.is_empty(),
        _ => false,
    };
    ok.then_some(name)
}

/// Whether the URL in `"<url> responded with ..."` is a session route: the
/// part before `/v1/client/` ends in `/s/<43 base64url characters>`.
fn on_session_route(s: &str) -> bool {
    let Some((url, _)) = s.rsplit_once(" responded with ") else {
        return false;
    };
    let Some((base, _)) = url.rsplit_once("/v1/client/") else {
        return false;
    };
    base.rsplit_once("/s/")
        .is_some_and(|(_, t)| t.len() == TOKEN_LEN && t.bytes().all(is_b64url))
}

/// The status code of `"<url> responded with <code> <reason>"`.
fn http_status(s: &str) -> Option<u16> {
    let (_, tail) = s.rsplit_once(" responded with ")?;
    tail.split(' ').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(s: &str) -> ServerUrl {
        ServerUrl::parse(s).unwrap()
    }

    #[test]
    fn debug_redacts_secret() {
        use base64::Engine;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
        let cfg = |avoid_snapshots| SyncConfig {
            url: "http://x".into(),
            client_id: Uuid::nil(),
            secret: vec![200u8; 32],
            avoid_snapshots,
        };
        for d in [format!("{:?}", cfg(false)), format!("{:#?}", cfg(true))] {
            assert!(!d.contains(&B64.encode([200u8; 32])), "{d}");
            assert!(!d.contains("200"), "{d}");
            assert!(d.contains("<redacted>"), "{d}");
        }
    }

    #[test]
    fn server_url_validation() {
        for (input, want) in [
            ("https://a.b", "https://a.b"),
            ("http://a.b", "http://a.b"),
            (
                "  https://tasks.example.com/sync/  ",
                "https://tasks.example.com/sync",
            ),
            ("http://127.0.0.1:8080/", "http://127.0.0.1:8080"),
        ] {
            assert_eq!(ServerUrl::parse(input).unwrap().as_str(), want, "{input}");
        }
        for bad in [
            "",
            "  ",
            "ftp://a",
            "example.com",
            "javascript:x",
            "http://",
            "https:///x",
            "http://?q",
            "https://#f",
            "http://h/x?y",
            "http://h/x#z",
            "http://h/x?y#z",
        ] {
            let r = ServerUrl::parse(bad);
            assert!(
                matches!(&r, Err(VelvetError::InvalidInput(m)) if m.starts_with("invalid server URL: ")),
                "{bad}: {r:?}"
            );
        }
    }

    fn srv(s: &str) -> taskchampion::Error {
        taskchampion::Error::Server(s.to_string())
    }

    #[test]
    fn maps_connection_failures_to_unreachable() {
        for e in [
            srv("error sending request for url (http://127.0.0.1:9/v1/x)"),
            // The user's URL mentions "encrypted" and "401": still just unreachable.
            srv("error sending request for url (http://encrypted.example/ (401))"),
            srv("http://h/ responded with 503 Service Unavailable"),
        ] {
            assert!(
                matches!(map_sync_error(e), VelvetError::SyncUnreachable(_)),
                "should be unreachable"
            );
        }
    }

    #[test]
    fn maps_through_anyhow_context() {
        use anyhow::Context;
        let wrap = |e: taskchampion::Error| {
            taskchampion::Error::Other(
                Err::<(), _>(e)
                    .context("Failed to synchronize with server")
                    .unwrap_err(),
            )
        };
        let e = wrap(srv("error sending request for url (http://x/)"));
        assert!(matches!(map_sync_error(e), VelvetError::SyncUnreachable(_)));
        let e = wrap(srv("http://x/ responded with 403 Forbidden"));
        assert!(matches!(map_sync_error(e), VelvetError::SyncRejected(_)));
    }

    #[test]
    fn maps_401_and_403_to_rejected() {
        for e in [
            srv("http://h/v1/x responded with 401 Unauthorized"),
            srv("http://h/v1/x responded with 403 Forbidden"),
        ] {
            let m = map_sync_error(e);
            assert!(matches!(&m, VelvetError::SyncRejected(s) if s.contains("responded with")));
        }
    }

    #[test]
    fn maps_decrypt_failure_to_rejected_and_ignores_url_text() {
        use anyhow::Context;
        let root = anyhow::anyhow!("error while unsealing encrypted value: Unspecified");
        let e = taskchampion::Error::Other(
            Err::<(), _>(root)
                .context("Failed to synchronize with server")
                .unwrap_err(),
        );
        assert!(matches!(map_sync_error(e), VelvetError::SyncRejected(_)));
        // A URL that merely contains the words must not be rejected.
        let e = srv("Could not parse http://encrypted/unsealing as a URL");
        assert!(matches!(map_sync_error(e), VelvetError::InvalidInput(_)));
        let e = taskchampion::Error::Other(anyhow::anyhow!("disk full at /encrypted/unsealing"));
        assert!(matches!(map_sync_error(e), VelvetError::Storage(_)));
    }

    #[test]
    fn status_404_and_429_are_unreachable() {
        for e in [
            srv("http://h/v1/x responded with 404 Not Found"),
            srv("http://h/v1/client/nope responded with 404 Not Found"),
            srv("http://h/v1/client/add-version/x responded with 404 Not Found"),
            srv("http://h/v1/x responded with 429 Too Many Requests"),
        ] {
            assert!(matches!(map_sync_error(e), VelvetError::SyncUnreachable(_)));
        }
    }

    #[test]
    fn status_404_on_a_client_route_is_unknown_account() {
        let id = Uuid::new_v4();
        for e in [
            srv(&format!(
                "http://h/sync/v1/client/add-version/{id} responded with 404 Not Found"
            )),
            srv(&format!(
                "http://h/v1/client/add-snapshot/{id} responded with 404 Not Found"
            )),
            srv(&format!(
                "http://h/v1/client/get-child-version/{id} responded with 404 Not Found"
            )),
            srv("http://h/v1/client/snapshot responded with 404 Not Found"),
            srv("http://h/v1/client/latest-version-id responded with 404 Not Found"),
        ] {
            let m = map_sync_error(e);
            assert!(matches!(&m, VelvetError::UnknownAccount(_)), "{m:?}");
            assert_eq!(m.kind(), "unknown_account");
        }
    }

    #[cfg(feature = "native")]
    fn mb(old: &ServerUrl, status: u16, location: Option<&str>) -> Option<ServerUrl> {
        moved_base(old, status, location, "")
    }

    #[test]
    #[cfg(feature = "native")]
    fn moved_base_rules() {
        let old = server("https://tasks.example.com/sync");
        let at = |base: &str| format!("{base}{MOVE_ROUTE}");
        let new = "https://new.example.com/sync";
        assert_eq!(mb(&old, 308, Some(&at(new))), Some(server(new)));
        assert_eq!(mb(&old, 301, Some(&at(new))), Some(server(new)));
        // An upgrade is fine, a downgrade is not.
        let plain = server("http://tasks.example.com/sync");
        assert_eq!(mb(&plain, 308, Some(&at(new))), Some(server(new)));
        assert_eq!(
            mb(&old, 308, Some(&at("http://new.example.com/sync"))),
            None
        );
        // Other statuses, a missing or relative Location, another route, or
        // the same base.
        for status in [200, 302, 303, 307, 404] {
            assert_eq!(mb(&old, status, Some(&at(new))), None, "{status}");
        }
        assert_eq!(mb(&old, 308, None), None);
        assert_eq!(mb(&old, 308, Some(MOVE_ROUTE)), None);
        assert_eq!(mb(&old, 308, Some("https://new.example.com/login")), None);
        assert_eq!(mb(&old, 308, Some(&format!("{}?x", at(new)))), None);
        assert_eq!(mb(&old, 308, Some(&at("ftp://new.example.com"))), None);
        assert_eq!(mb(&old, 308, Some(&at(old.as_str()))), None);
    }

    const TOKEN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ";

    fn session() -> Session {
        Session::new(TOKEN.to_string()).unwrap()
    }

    #[test]
    fn session_url_and_server_of() {
        let base = server("https://h/sync");
        let url = session_url(&base, &session());
        assert_eq!(url.as_str(), format!("https://h/sync/s/{TOKEN}"));
        assert_eq!(server_of(url.as_str()), "https://h/sync");
        assert_eq!(server_of("https://h/sync"), "https://h/sync");
        assert!(Session::new("short".into()).is_err());
        assert!(Session::new(format!("{}=", &TOKEN[..42])).is_err());
        assert!(!format!("{:?}", session()).contains(TOKEN));
    }

    #[test]
    fn redact_replaces_every_token_segment() {
        assert_eq!(
            redact(&format!(
                "http://h/s/{TOKEN}/v1/client/x and http://g/s/other/v1"
            )),
            "http://h/s/<token>/v1/client/x and http://g/s/<token>/v1"
        );
        assert_eq!(redact(&format!("http://h/s/{TOKEN}")), "http://h/s/<token>");
        assert_eq!(
            redact(&format!("for url (http://h/s/{TOKEN})")),
            "for url (http://h/s/<token>)"
        );
        assert_eq!(redact("http://h/sync/v1"), "http://h/sync/v1");
    }

    #[test]
    fn sync_errors_never_carry_the_token() {
        let id = Uuid::new_v4();
        let u = format!("http://h/s/{TOKEN}/v1/client/get-child-version/{id}");
        let mut errs: Vec<_> = [401, 403, 404, 410, 423, 500]
            .iter()
            .map(|c| srv(&format!("{u} responded with {c} Status")))
            .collect();
        errs.push(srv(&format!("error sending request for url ({u})")));
        for e in errs {
            let m = map_sync_error(e);
            let shown = format!("{m}");
            assert!(!shown.contains(TOKEN), "{shown}");
            assert!(!format!("{m:?}").contains(TOKEN));
            if !matches!(m, VelvetError::SignedOut | VelvetError::RotationInProgress) {
                assert!(shown.contains("/s/<token>"), "{shown}");
            }
        }
    }

    #[test]
    fn status_401_on_a_session_route_is_signed_out() {
        let id = Uuid::new_v4();
        let e = srv(&format!(
            "http://h/s/{TOKEN}/v1/client/add-version/{id} responded with 401 Unauthorized"
        ));
        assert_eq!(map_sync_error(e), VelvetError::SignedOut);
        let e = srv(&format!(
            "http://h/v1/client/add-version/{id} responded with 401 Unauthorized"
        ));
        assert!(matches!(map_sync_error(e), VelvetError::SyncRejected(_)));
    }

    #[test]
    fn status_423_is_rotation_in_progress() {
        let id = Uuid::new_v4();
        for u in [
            format!("http://h/s/{TOKEN}/v1/client/add-version/{id}"),
            format!("http://h/v1/client/add-version/{id}"),
        ] {
            let e = srv(&format!("{u} responded with 423 Locked"));
            assert_eq!(map_sync_error(e), VelvetError::RotationInProgress);
        }
    }

    #[test]
    fn session_config_uses_the_format() {
        let key = EncryptionKey::generate();
        let id = Uuid::new_v4();
        let cfg = SyncConfig::session(
            &server("https://h/sync"),
            &session(),
            id,
            &key,
            KeyFormat::Raw,
            false,
        );
        assert_eq!(cfg.secret, key.secret(KeyFormat::Raw));
        assert_eq!(cfg.url, format!("https://h/sync/s/{TOKEN}"));
        assert_eq!(cfg.client_id, id);
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains(TOKEN) && dbg.contains("/s/<token>"), "{dbg}");
    }

    #[test]
    #[cfg(feature = "native")]
    fn moved_base_with_a_session_suffix() {
        let old = server("https://tasks.example.com/sync");
        let suffix = format!("/s/{TOKEN}");
        let loc = |base: &str, t: &str| format!("{base}/s/{t}{MOVE_ROUTE}");
        let new = "https://new.example.com/sync";
        assert_eq!(
            moved_base(&old, 308, Some(&loc(new, TOKEN)), &suffix),
            Some(server(new))
        );
        let other = "ZbcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ";
        assert_eq!(moved_base(&old, 308, Some(&loc(new, other)), &suffix), None);
        // A downgrade, the same base and a query are each refused.
        assert_eq!(
            moved_base(
                &server("https://tasks.example.com/sync"),
                308,
                Some(&loc("http://new.example.com/sync", TOKEN)),
                &suffix
            ),
            None
        );
        assert_eq!(
            moved_base(&old, 308, Some(&loc(old.as_str(), TOKEN)), &suffix),
            None
        );
        assert_eq!(
            moved_base(&old, 308, Some(&format!("{}?x", loc(new, TOKEN))), &suffix),
            None
        );
        // A plain-route Location doesn't satisfy a session suffix.
        assert_eq!(
            moved_base(&old, 308, Some(&format!("{new}{MOVE_ROUTE}")), &suffix),
            None
        );
    }

    #[test]
    fn history_mismatch_on_410_and_out_of_sync() {
        let id = Uuid::new_v4();
        for e in [
            srv(&format!(
                "http://h/sync/v1/client/get-child-version/{id} responded with 410 Gone"
            )),
            taskchampion::Error::OutOfSync,
        ] {
            let m = map_sync_error(e);
            assert!(matches!(&m, VelvetError::HistoryMismatch(_)), "{m:?}");
            assert_eq!(m.kind(), "history_mismatch");
        }
        // 410 elsewhere is not about this account's history.
        let e = srv("http://h/v1/other/get-child-version/x responded with 410 Gone");
        assert!(matches!(map_sync_error(e), VelvetError::Storage(_)));
        // An unimplemented route is still a rejection.
        let e = taskchampion::Error::ServerUnimplemented;
        assert!(matches!(map_sync_error(e), VelvetError::SyncRejected(_)));
    }

    #[test]
    fn guard_refusal_is_unknown_account() {
        use anyhow::Context;
        let e = taskchampion::Error::Other(
            Err::<(), _>(taskchampion::Error::Other(NoAccount.into()))
                .context("Failed to synchronize with server")
                .unwrap_err(),
        );
        let m = map_sync_error(e);
        assert!(matches!(&m, VelvetError::UnknownAccount(_)), "{m:?}");
    }

    #[test]
    fn probe_error_classes() {
        use anyhow::Context;
        let e = srv("error sending request for url (http://127.0.0.1:9/v1/x)");
        assert_eq!(probe_error(&e), ServerProbe::Unreachable);
        let e = srv("http://h/v1/client/x responded with 403 Forbidden");
        assert_eq!(probe_error(&e), ServerProbe::Refused);
        let e = srv("http://h/v1/client/x responded with 500 Internal Server Error");
        assert_eq!(probe_error(&e), ServerProbe::NotASyncServer);
        let e = srv("Response did not have expected content-type");
        assert_eq!(probe_error(&e), ServerProbe::NotASyncServer);
        let e = taskchampion::Error::Other(anyhow::anyhow!(
            "Response does not have X-Parent-Version-Id header"
        ));
        assert_eq!(probe_error(&e), ServerProbe::NotASyncServer);
        let e = taskchampion::Error::Other(
            Err::<(), _>(anyhow::anyhow!("error while unsealing encrypted value: x"))
                .context("ctx")
                .unwrap_err(),
        );
        assert_eq!(probe_error(&e), ServerProbe::HasData);
    }

    /// A `Server` whose nil-child read answers `check`, and that counts
    /// uploads.
    struct Scripted {
        check: fn() -> TcResult<GetVersionResult>,
        added: usize,
    }

    #[async_trait::async_trait(?Send)]
    impl Server for Scripted {
        async fn add_version(
            &mut self,
            _: VersionId,
            _: HistorySegment,
        ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
            self.added += 1;
            Ok((AddVersionResult::Ok(Uuid::new_v4()), SnapshotUrgency::None))
        }
        async fn get_child_version(&mut self, _: VersionId) -> TcResult<GetVersionResult> {
            (self.check)()
        }
        async fn add_snapshot(&mut self, _: VersionId, _: Snapshot) -> TcResult<()> {
            Ok(())
        }
        async fn get_snapshot(&mut self) -> TcResult<Option<(VersionId, Snapshot)>> {
            Ok(None)
        }
        async fn latest_version_id(&mut self) -> TcResult<VersionId> {
            Err(taskchampion::Error::ServerUnimplemented)
        }
    }

    fn guarded(check: fn() -> TcResult<GetVersionResult>) -> GuardedServer {
        GuardedServer::new(Box::new(Scripted { check, added: 0 }))
    }

    async fn upload(g: &mut GuardedServer) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
        g.add_version(Uuid::new_v4(), b"x".to_vec()).await
    }

    /// The guard goes ahead only when the check shows the account's history
    /// (a version, or `410`); a failed check is the sync's error, and nothing
    /// is uploaded.
    #[tokio::test]
    async fn guard_goes_ahead_only_on_a_version_or_410() {
        let transient = || {
            Err(srv(
                "http://h/v1/client/get-child-version/00000000-0000-0000-0000-000000000000 responded with 503 Service Unavailable",
            ))
        };
        let mut g = guarded(transient);
        let e = upload(&mut g).await.unwrap_err();
        assert!(matches!(map_sync_error(e), VelvetError::SyncUnreachable(_)));
        assert!(
            !g.state().checked,
            "a failed check must not count as passed"
        );
        let e = upload(&mut g).await.unwrap_err();
        assert!(matches!(map_sync_error(e), VelvetError::SyncUnreachable(_)));

        let offline = || Err(srv("error sending request for url (http://h/v1/x)"));
        let mut g = guarded(offline);
        assert!(upload(&mut g).await.is_err());

        let gone = || {
            Err(srv(
                "http://h/v1/client/get-child-version/00000000-0000-0000-0000-000000000000 responded with 410 Gone",
            ))
        };
        let mut g = guarded(gone);
        upload(&mut g).await.unwrap();
        assert!(g.state().checked);

        let version = || {
            Ok(GetVersionResult::Version {
                version_id: Uuid::new_v4(),
                parent_version_id: Uuid::nil(),
                history_segment: Vec::new(),
            })
        };
        let mut g = guarded(version);
        upload(&mut g).await.unwrap();
        upload(&mut g).await.unwrap();

        let none = || Ok(GetVersionResult::NoSuchVersion);
        let mut g = guarded(none);
        let e = upload(&mut g).await.unwrap_err();
        assert!(matches!(map_sync_error(e), VelvetError::UnknownAccount(_)));
    }

    /// A kept connection checks the account again in every sync, and notes
    /// only that sync's first upload.
    #[tokio::test]
    async fn a_kept_connection_starts_each_sync_unchecked() {
        thread_local!(static GONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
        let answer = || {
            Ok(if GONE.get() {
                GetVersionResult::NoSuchVersion
            } else {
                GetVersionResult::Version {
                    version_id: Uuid::new_v4(),
                    parent_version_id: Uuid::nil(),
                    history_segment: Vec::new(),
                }
            })
        };
        let cfg = SyncConfig {
            url: "http://h".into(),
            client_id: Uuid::nil(),
            secret: b"x".to_vec(),
            avoid_snapshots: false,
        };
        let mut c = Connection::over(
            &cfg,
            Box::new(Scripted {
                check: answer,
                added: 0,
            }),
        );
        let x = || b"x".to_vec();
        let server = c.start_sync();
        server.add_version(Uuid::nil(), x()).await.unwrap();
        server.add_version(Uuid::new_v4(), x()).await.unwrap();
        GONE.set(true);
        // Checked once per sync, so this one still goes through.
        server.add_version(Uuid::new_v4(), x()).await.unwrap();
        assert!(c.first_upload().is_some());

        let server = c.start_sync();
        let e = server.add_version(Uuid::new_v4(), x()).await.unwrap_err();
        assert!(matches!(map_sync_error(e), VelvetError::UnknownAccount(_)));
        assert_eq!(c.first_upload(), None);
    }

    /// `check_key`'s reading of each answer (the scripted server has no
    /// snapshot); it never uploads.
    #[tokio::test]
    async fn check_key_answers() {
        async fn check(answer: fn() -> TcResult<GetVersionResult>) -> Result<KeyCheck> {
            let mut s = Scripted {
                check: answer,
                added: 0,
            };
            let r = check_key_on(&mut s).await;
            assert_eq!(s.added, 0);
            r
        }
        let version = || {
            Ok(GetVersionResult::Version {
                version_id: Uuid::new_v4(),
                parent_version_id: Uuid::nil(),
                history_segment: Vec::new(),
            })
        };
        assert_eq!(check(version).await, Ok(KeyCheck::Unlocks));
        let none = || Ok(GetVersionResult::NoSuchVersion);
        assert_eq!(check(none).await, Ok(KeyCheck::NoData));
        let gone = || {
            Err(srv(
                "http://h/s/x/v1/client/get-child-version/00000000-0000-0000-0000-000000000000 responded with 410 Gone",
            ))
        };
        assert_eq!(check(gone).await, Ok(KeyCheck::NoData));
        let sealed = || {
            use anyhow::Context;
            Err(taskchampion::Error::Other(
                Err::<(), _>(anyhow::anyhow!("error while unsealing encrypted value: x"))
                    .context("ctx")
                    .unwrap_err(),
            ))
        };
        assert_eq!(check(sealed).await, Err(VelvetError::WrongKey));
        let offline = || Err(srv("error sending request for url (http://h/v1/x)"));
        assert!(matches!(
            check(offline).await,
            Err(VelvetError::SyncUnreachable(_))
        ));
    }
}
