//! Sync configuration, the shareable sync key, and error mapping.

use crate::error::{PrioError, Result};
use crate::key::{EncryptionKey, KeyFormat};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use taskchampion::server::{
    AddVersionResult, GetVersionResult, HistorySegment, Snapshot, SnapshotUrgency, VersionId,
};
use taskchampion::{Server, ServerConfig};
use uuid::Uuid;

const PREFIX: &str = "prio1:";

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
    /// The configuration for syncing `key`'s account with the server at `server`.
    pub fn new(server: &ServerUrl, key: &SyncKey, avoid_snapshots: bool) -> SyncConfig {
        key.config(server, avoid_snapshots)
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
            Err(PrioError::InvalidInput(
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
}

/// A sync server's base URL: `http://` or `https://`, a non-empty host, no
/// query or fragment, no surrounding whitespace and no trailing slash.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerUrl(String);

impl ServerUrl {
    pub fn parse(s: &str) -> Result<ServerUrl> {
        let bad = |m: &str| PrioError::InvalidInput(format!("invalid server URL: {m}"));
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

/// Everything needed to pair a device: client id and encryption secret, plus
/// the server the key was created on. That URL only fills in the server
/// setting when a key is entered; syncing uses the device's [`ServerUrl`].
#[derive(Clone, PartialEq)]
pub struct SyncKey {
    pub url: String,
    pub client_id: Uuid,
    pub secret: [u8; 32],
}

impl std::fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncKey")
            .field("url", &self.url)
            .field("client_id", &self.client_id)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct Wire {
    u: String,
    c: Uuid,
    s: String,
}

fn bad(msg: &str) -> PrioError {
    PrioError::InvalidInput(format!("invalid sync key: {msg}"))
}

impl SyncKey {
    /// A new key with a random client id and a secret from the OS CSPRNG
    /// (`crypto.getRandomValues` in the browser).
    pub fn generate(url: &str) -> SyncKey {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("operating system randomness is available");
        SyncKey {
            url: url.to_string(),
            client_id: Uuid::new_v4(),
            secret,
        }
    }

    pub fn encode(&self) -> String {
        let wire = Wire {
            u: self.url.clone(),
            c: self.client_id,
            s: B64.encode(self.secret),
        };
        let json = serde_json::to_vec(&wire).expect("sync key serializes");
        format!("{PREFIX}{}", B64.encode(json))
    }

    pub fn decode(s: &str) -> Result<SyncKey> {
        let body = s.trim().strip_prefix(PREFIX).ok_or_else(|| bad("prefix"))?;
        let json = B64.decode(body).map_err(|_| bad("not base64"))?;
        let wire: Wire = serde_json::from_slice(&json).map_err(|_| bad("not valid JSON"))?;
        if !(wire.u.starts_with("http://") || wire.u.starts_with("https://")) {
            return Err(bad("server URL must start with http:// or https://"));
        }
        let after_scheme = wire.u.split_once("://").map_or("", |(_, r)| r);
        let host = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        if host.is_empty() {
            return Err(bad("server URL has no host"));
        }
        let secret = B64.decode(&wire.s).map_err(|_| bad("secret not base64"))?;
        let secret: [u8; 32] = secret
            .try_into()
            .map_err(|_| bad("secret must be 32 bytes"))?;
        Ok(SyncKey {
            url: wire.u,
            client_id: wire.c,
            secret,
        })
    }

    /// The configuration for syncing this key's account with `server`.
    /// `self.url` is not used.
    pub fn config(&self, server: &ServerUrl, avoid_snapshots: bool) -> SyncConfig {
        SyncConfig {
            url: server.as_str().to_string(),
            client_id: self.client_id,
            secret: self.secret.to_vec(),
            avoid_snapshots,
        }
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

/// The route [`check_moved`] asks for: the same read as [`probe`].
#[cfg(feature = "native")]
const MOVE_ROUTE: &str = "/v1/client/get-child-version/00000000-0000-0000-0000-000000000000";

/// Whether the server at `server` has moved, and where to. A moved server's
/// old address answers every request with a redirect to the same path on the
/// new base. This makes one request to [`MOVE_ROUTE`] without following
/// redirects, and returns the new base only when:
/// - the answer is a `301` or `308` whose `Location` ends with that route
///   (the new base is `Location` minus the route);
/// - the scheme is kept or upgraded (`https` to `http` is refused);
/// - [`probe`] at the new base reports [`ServerProbe::HasData`] for
///   `client_id`.
///
/// Any other answer is `Ok(None)`, and so is no answer at all (network, DNS
/// or TLS failure): an old address that can't be reached has not said it
/// moved. Callers that must know whether the question was answered, to decide
/// when to ask again, rely on the sync that follows failing as unreachable.
#[cfg(feature = "native")]
pub async fn check_moved(server: &ServerUrl, client_id: Uuid) -> Result<Option<ServerUrl>> {
    check_moved_at(server, server.as_str(), "", client_id).await
}

/// [`check_moved`] for a session: asks `<server>/s/<token>` + [`MOVE_ROUTE`].
/// The `Location` must end with `/s/<token>` + [`MOVE_ROUTE`] (the token
/// moved with the database); the probe then runs at the new session URL.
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
        .map_err(|e| PrioError::Storage(redact(&e.to_string())))?;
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
    let probed = if suffix.is_empty() {
        new.clone()
    } else {
        ServerUrl(format!("{}{suffix}", new.as_str()))
    };
    Ok((probe(&probed, client_id).await == ServerProbe::HasData).then_some(new))
}

/// The new base a redirect points at, by [`check_moved`]'s rules, before the
/// probe. `suffix` is `""` or `/s/<token>`: what `Location` must carry
/// between the new base and [`MOVE_ROUTE`].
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
/// [`PrioError::WrongKey`]. With no such version (`NoSuchVersion`, or the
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
        Err(taskchampion::Error::Server(s)) if http_status(&s) == Some(410) => {}
        Err(e) => return Err(key_error(e)),
    }
    match server.get_snapshot().await {
        Ok(Some(_)) => Ok(KeyCheck::Unlocks),
        Ok(None) => Ok(KeyCheck::NoData),
        Err(e) => Err(key_error(e)),
    }
}

/// [`PrioError::WrongKey`] for a decrypt failure, else [`map_sync_error`].
fn key_error(e: taskchampion::Error) -> PrioError {
    if let taskchampion::Error::Other(a) = &e {
        let root = a.chain().last().map(|c| c.to_string()).unwrap_or_default();
        if root.starts_with("error while unsealing") {
            return PrioError::WrongKey;
        }
    }
    map_sync_error(e)
}

/// The server every sync goes through: `cfg`'s sync server behind the
/// [`GuardedServer`] check.
pub(crate) async fn connect(cfg: &SyncConfig) -> Result<Box<dyn Server>> {
    Ok(connect_recording(cfg).await?.0)
}

/// The first version an upload added with the nil parent, once the server
/// accepted it (see [`connect_recording`]).
pub(crate) type FirstUpload = std::sync::Arc<std::sync::Mutex<Option<VersionId>>>;

/// [`connect`], plus where the guarded server notes the id of the first
/// version it uploads with the nil parent (a replica's first upload to this
/// server). It is noted as soon as the server accepts it, so it is known
/// even when the sync fails afterwards.
pub(crate) async fn connect_recording(cfg: &SyncConfig) -> Result<(Box<dyn Server>, FirstUpload)> {
    let guarded = GuardedServer::new(raw_server(cfg).await?);
    let first = guarded.first_upload.clone();
    Ok((Box::new(guarded), first))
}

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
pub(crate) fn upload_refusal(probe: ServerProbe) -> PrioError {
    match probe {
        ServerProbe::Unreachable => {
            PrioError::SyncUnreachable("couldn't reach that address".into())
        }
        ServerProbe::Refused => PrioError::SyncRejected("this server refuses your account".into()),
        ServerProbe::NotASyncServer => PrioError::InvalidInput("not a sync server".into()),
        ServerProbe::HasData | ServerProbe::NoData => PrioError::InvalidInput(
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
/// No Prio replica could then join the account there: they all replay from
/// the nil version, and the server answers `410` for it.
///
/// Before the first `add_version` with a non-nil parent in a sync, this asks
/// for the nil version's child. Only an answer that shows the account's
/// history lets the upload go ahead: a version, or the `410` of an account
/// whose history starts elsewhere (the server's own answer then decides).
/// `NoSuchVersion` (no versions for the account) stops the sync with
/// [`NoAccount`], mapped to [`PrioError::UnknownAccount`], and any other
/// failure (offline, a timeout, a `5xx`) stops it with that error; nothing
/// is uploaded and the next upload asks again.
struct GuardedServer {
    inner: Box<dyn Server>,
    /// Whether this sync already passed the check.
    checked: bool,
    first_upload: FirstUpload,
}

impl GuardedServer {
    fn new(inner: Box<dyn Server>) -> GuardedServer {
        GuardedServer {
            inner,
            checked: false,
            first_upload: Default::default(),
        }
    }
}

/// The guard's refusal (see [`GuardedServer`]).
#[derive(Debug, thiserror::Error)]
#[error("this server has no versions for this account")]
struct NoAccount;

type TcResult<T> = std::result::Result<T, taskchampion::Error>;

#[async_trait::async_trait(?Send)]
impl Server for GuardedServer {
    async fn add_version(
        &mut self,
        parent_version_id: VersionId,
        history_segment: HistorySegment,
    ) -> TcResult<(AddVersionResult, SnapshotUrgency)> {
        if !parent_version_id.is_nil() && !self.checked {
            match self.inner.get_child_version(Uuid::nil()).await {
                Ok(GetVersionResult::Version { .. }) => {}
                Err(taskchampion::Error::Server(s)) if http_status(&s) == Some(410) => {}
                Ok(GetVersionResult::NoSuchVersion) => {
                    return Err(taskchampion::Error::Other(NoAccount.into()));
                }
                Err(e) => return Err(e),
            }
            self.checked = true;
        }
        let out = self
            .inner
            .add_version(parent_version_id, history_segment)
            .await;
        if parent_version_id.is_nil()
            && let Ok((AddVersionResult::Ok(id), _)) = &out
        {
            let mut first = self.first_upload.lock().unwrap_or_else(|e| e.into_inner());
            first.get_or_insert(*id);
        }
        out
    }

    async fn get_child_version(
        &mut self,
        parent_version_id: VersionId,
    ) -> TcResult<GetVersionResult> {
        self.inner.get_child_version(parent_version_id).await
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

/// Maps a TaskChampion error from a sync call onto a typed error. The
/// message (including the anyhow cause chain) is kept in the result, with
/// any session token in it redacted ([`redact`]).
///
/// TaskChampion flattens HTTP failures into `Error::Server(String)` before we
/// see them, so the type is gone. We therefore match only on the fixed prefix
/// or suffix of those messages, never on text that can contain the user's URL
/// (`"<url> responded with <code> <reason>"`, `"error sending request ..."`).
pub(crate) fn map_sync_error(e: taskchampion::Error) -> PrioError {
    // Classify the original text, then keep only the redacted one.
    let kind = classify(&e);
    let msg = redact(&format!("{e:#}"));
    match kind {
        Kind::SignedOut => PrioError::SignedOut,
        Kind::Rotation => PrioError::RotationInProgress,
        Kind::Unreachable => PrioError::SyncUnreachable(msg),
        Kind::Rejected => PrioError::SyncRejected(msg),
        Kind::UnknownAccount => PrioError::UnknownAccount(msg),
        Kind::HistoryMismatch => PrioError::HistoryMismatch(msg),
        Kind::Invalid => PrioError::InvalidInput(msg),
        Kind::Other => PrioError::Storage(msg),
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
    fn sync_key_roundtrip_and_rejects() {
        let k = SyncKey::generate("https://sync.example.com");
        let s = k.encode();
        assert!(s.starts_with("prio1:"));
        assert_eq!(SyncKey::decode(&s).unwrap(), k);
        assert_ne!(SyncKey::generate("x").secret, k.secret);
        // The server comes from the setting, not the key.
        let cfg = k.config(&server("https://new.example.com/sync/"), true);
        assert_eq!(cfg.url, "https://new.example.com/sync");
        assert_eq!(cfg.client_id, k.client_id);
        assert_eq!(cfg.secret, k.secret.to_vec());
        assert!(cfg.avoid_snapshots);
        assert_eq!(
            SyncConfig::new(&server("https://new.example.com/sync"), &k, true),
            cfg
        );

        let bad = |s: &str| matches!(SyncKey::decode(s), Err(PrioError::InvalidInput(_)));
        assert!(bad(&s.replace("prio1:", "prio2:")));
        assert!(bad("prio1:!!!not base64!!!"));
        assert!(bad("prio1:bm90IGpzb24")); // "not json"
        // Wrong secret length.
        let short = format!(
            r#"{{"u":"http://x","c":"{}","s":"{}"}}"#,
            uuid::Uuid::new_v4(),
            B64.encode([1u8; 31])
        );
        assert!(bad(&format!("prio1:{}", B64.encode(short))));
    }

    #[test]
    fn debug_redacts_secret() {
        let k = SyncKey {
            url: "http://x".into(),
            client_id: Uuid::nil(),
            secret: [200u8; 32],
        };
        let s = server("http://x");
        let mut out = vec![format!("{k:?}"), format!("{:?}", k.config(&s, false))];
        out.push(format!("{:#?}", k.config(&s, true)));
        for d in out {
            assert!(!d.contains(&B64.encode(k.secret)), "{d}");
            assert!(!d.contains("200"), "{d}");
            assert!(d.contains("<redacted>"), "{d}");
        }
    }

    #[test]
    fn decode_validates_url() {
        let enc = |url: &str| {
            let mut k = SyncKey::generate("http://ok");
            k.url = url.into();
            k.encode()
        };
        assert!(SyncKey::decode(&enc("https://a.b")).is_ok());
        assert!(SyncKey::decode(&enc("http://a.b")).is_ok());
        for bad in ["", "ftp://a", "example.com", "javascript:x"] {
            assert!(
                matches!(SyncKey::decode(&enc(bad)), Err(PrioError::InvalidInput(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn decode_rejects_url_without_host() {
        let enc = |url: &str| {
            let mut k = SyncKey::generate("http://ok");
            k.url = url.into();
            k.encode()
        };
        for url in ["http://", "https:///x", "http://?q", "https://#f"] {
            let r = SyncKey::decode(&enc(url));
            assert!(
                matches!(&r, Err(PrioError::InvalidInput(m)) if m.starts_with("invalid sync key: ")),
                "{url}: {r:?}"
            );
        }
        assert!(SyncKey::decode(&enc("http://h/x?y#z")).is_ok());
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
                matches!(&r, Err(PrioError::InvalidInput(m)) if m.starts_with("invalid server URL: ")),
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
                matches!(map_sync_error(e), PrioError::SyncUnreachable(_)),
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
        assert!(matches!(map_sync_error(e), PrioError::SyncUnreachable(_)));
        let e = wrap(srv("http://x/ responded with 403 Forbidden"));
        assert!(matches!(map_sync_error(e), PrioError::SyncRejected(_)));
    }

    #[test]
    fn maps_401_and_403_to_rejected() {
        for e in [
            srv("http://h/v1/x responded with 401 Unauthorized"),
            srv("http://h/v1/x responded with 403 Forbidden"),
        ] {
            let m = map_sync_error(e);
            assert!(matches!(&m, PrioError::SyncRejected(s) if s.contains("responded with")));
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
        assert!(matches!(map_sync_error(e), PrioError::SyncRejected(_)));
        // A URL that merely contains the words must not be rejected.
        let e = srv("Could not parse http://encrypted/unsealing as a URL");
        assert!(matches!(map_sync_error(e), PrioError::InvalidInput(_)));
        let e = taskchampion::Error::Other(anyhow::anyhow!("disk full at /encrypted/unsealing"));
        assert!(matches!(map_sync_error(e), PrioError::Storage(_)));
    }

    #[test]
    fn status_404_and_429_are_unreachable() {
        for e in [
            srv("http://h/v1/x responded with 404 Not Found"),
            srv("http://h/v1/client/nope responded with 404 Not Found"),
            srv("http://h/v1/client/add-version/x responded with 404 Not Found"),
            srv("http://h/v1/x responded with 429 Too Many Requests"),
        ] {
            assert!(matches!(map_sync_error(e), PrioError::SyncUnreachable(_)));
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
            assert!(matches!(&m, PrioError::UnknownAccount(_)), "{m:?}");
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
            if !matches!(m, PrioError::SignedOut | PrioError::RotationInProgress) {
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
        assert_eq!(map_sync_error(e), PrioError::SignedOut);
        let e = srv(&format!(
            "http://h/v1/client/add-version/{id} responded with 401 Unauthorized"
        ));
        assert!(matches!(map_sync_error(e), PrioError::SyncRejected(_)));
    }

    #[test]
    fn status_423_is_rotation_in_progress() {
        let id = Uuid::new_v4();
        for u in [
            format!("http://h/s/{TOKEN}/v1/client/add-version/{id}"),
            format!("http://h/v1/client/add-version/{id}"),
        ] {
            let e = srv(&format!("{u} responded with 423 Locked"));
            assert_eq!(map_sync_error(e), PrioError::RotationInProgress);
        }
    }

    #[test]
    fn session_config_uses_the_format() {
        let key = EncryptionKey::generate();
        let id = Uuid::new_v4();
        for format in [KeyFormat::Legacy, KeyFormat::Raw] {
            let cfg = SyncConfig::session(
                &server("https://h/sync"),
                &session(),
                id,
                &key,
                format,
                false,
            );
            assert_eq!(cfg.secret, key.secret(format));
            assert_eq!(cfg.url, format!("https://h/sync/s/{TOKEN}"));
            assert_eq!(cfg.client_id, id);
            let dbg = format!("{cfg:?}");
            assert!(!dbg.contains(TOKEN) && dbg.contains("/s/<token>"), "{dbg}");
        }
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
            assert!(matches!(&m, PrioError::HistoryMismatch(_)), "{m:?}");
            assert_eq!(m.kind(), "history_mismatch");
        }
        // 410 elsewhere is not about this account's history.
        let e = srv("http://h/v1/other/get-child-version/x responded with 410 Gone");
        assert!(matches!(map_sync_error(e), PrioError::Storage(_)));
        // An unimplemented route is still a rejection.
        let e = taskchampion::Error::ServerUnimplemented;
        assert!(matches!(map_sync_error(e), PrioError::SyncRejected(_)));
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
        assert!(matches!(&m, PrioError::UnknownAccount(_)), "{m:?}");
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
        assert!(matches!(map_sync_error(e), PrioError::SyncUnreachable(_)));
        assert!(!g.checked, "a failed check must not count as passed");
        let e = upload(&mut g).await.unwrap_err();
        assert!(matches!(map_sync_error(e), PrioError::SyncUnreachable(_)));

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
        assert!(g.checked);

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
        assert!(matches!(map_sync_error(e), PrioError::UnknownAccount(_)));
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
        assert_eq!(check(sealed).await, Err(PrioError::WrongKey));
        let offline = || Err(srv("error sending request for url (http://h/v1/x)"));
        assert!(matches!(
            check(offline).await,
            Err(PrioError::SyncUnreachable(_))
        ));
    }
}
