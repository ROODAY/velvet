//! The data dir's settings and secrets.
//!
//! - `session.token`: the session token (secret).
//! - `encryption.key`: the key's 43-character raw string (secret).
//! - `account.json`: `{server, email, client_id, key_format}`, no secrets.
//! - `server.url`: the sync server, then the time of the last move check.
//! - `last_client_id`: the account this replica last synced with.
//! - `last_account.json`: `{uid, email}` of the account this device last
//!   signed in to (`uid` is absent when its server sent none), for the
//!   cross-account question.
//! - `encryption.key.pending`: during `velvet key rotate`, from just before
//!   the commit until its outcome is known, the new key and the client ids
//!   (secret).
//! - `taskwarrior.rc`: Taskwarrior's sync settings from `velvet taskwarrior`,
//!   its token and the key (secret).
//! - `taskwarrior.json`: `{token_id}`, the id of Taskwarrior's token.
//!
//! The first three, the pending key and `taskwarrior.rc` are written by
//! [`write_private`].

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What [`migrate_from_prio`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum MigrateOutcome {
    /// The old folder was renamed to the new one.
    Moved,
    /// There is no old folder, or the folder is the new one already.
    NothingToMove,
    /// Both exist: nothing was touched.
    BothExist,
}

/// Renames the data folder Prio used (`old`) to the Velvet one (`new`), when
/// only the old one exists. No copying: the files stay as they are.
pub fn migrate_from_prio(old: &Path, new: &Path) -> std::io::Result<MigrateOutcome> {
    match (old.exists(), new.exists()) {
        (false, _) => Ok(MigrateOutcome::NothingToMove),
        (true, true) => Ok(MigrateOutcome::BothExist),
        (true, false) => {
            std::fs::rename(old, new)?;
            Ok(MigrateOutcome::Moved)
        }
    }
}
use velvet_core::key::{EncryptionKey, parse_key};
use velvet_core::sync::{ServerUrl, Session};

pub const LAST_CLIENT_FILE: &str = "last_client_id";
/// `{uid, email}`: the account this device last signed in to.
pub const LAST_ACCOUNT_FILE: &str = "last_account.json";
/// The server setting: its URL, then the time of the last move check.
pub const SERVER_FILE: &str = "server.url";
pub const SESSION_FILE: &str = "session.token";
pub const ACCOUNT_FILE: &str = "account.json";
pub const ENCRYPTION_KEY_FILE: &str = "encryption.key";
pub const PENDING_KEY_FILE: &str = "encryption.key.pending";
/// Taskwarrior's sync settings, which a taskrc includes (secret).
pub const TASKWARRIOR_RC_FILE: &str = "taskwarrior.rc";
/// `{"token_id": i64}`: the token `velvet taskwarrior` made last.
pub const TASKWARRIOR_FILE: &str = "taskwarrior.json";

/// Every file of the CLI's own in the data dir.
pub const CLI_FILES: [&str; 9] = [
    SESSION_FILE,
    ENCRYPTION_KEY_FILE,
    PENDING_KEY_FILE,
    ACCOUNT_FILE,
    LAST_CLIENT_FILE,
    LAST_ACCOUNT_FILE,
    SERVER_FILE,
    TASKWARRIOR_RC_FILE,
    TASKWARRIOR_FILE,
];

/// Whether `name` is a leftover the CLI made beside its files: a pending key
/// set aside ([`set_pending_key_aside`]: `encryption.key.pending.damaged`,
/// `.damaged.2`, ...) or a [`write_private`] temporary file
/// (`.<file>.<uuid>.tmp`) that a crash left behind.
pub fn is_leftover(name: &str) -> bool {
    let aside = format!("{PENDING_KEY_FILE}.damaged");
    if let Some(rest) = name.strip_prefix(&aside) {
        return rest.is_empty()
            || rest
                .strip_prefix('.')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    }
    let Some(inner) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else {
        return false;
    };
    CLI_FILES.iter().any(|f| {
        inner
            .strip_prefix(f)
            .and_then(|r| r.strip_prefix('.'))
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    })
}

/// The server setting.
pub struct ServerSetting {
    pub url: ServerUrl,
    /// When the server was last asked whether it moved. `None`: ask next time.
    pub checked: Option<DateTime<Utc>>,
}

pub fn read_server(dir: &Path) -> Option<ServerSetting> {
    let text = std::fs::read_to_string(dir.join(SERVER_FILE)).ok()?;
    let mut lines = text.lines();
    let url = ServerUrl::parse(lines.next()?.trim()).ok()?;
    let checked = lines
        .next()
        .and_then(|l| DateTime::parse_from_rfc3339(l.trim()).ok())
        .map(|t| t.with_timezone(&Utc));
    Some(ServerSetting { url, checked })
}

/// Whether `server.url` exists with something in it that isn't a server URL.
/// (A missing or empty file is just unset.)
pub fn server_setting_damaged(dir: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(dir.join(SERVER_FILE)) else {
        return false;
    };
    let first = text.lines().next().unwrap_or("").trim();
    !first.is_empty() && ServerUrl::parse(first).is_err()
}

pub fn write_server(dir: &Path, url: &ServerUrl, checked: Option<DateTime<Utc>>) -> Result<()> {
    create_data_dir(dir)?;
    let when = checked.map(|t| t.to_rfc3339()).unwrap_or_default();
    std::fs::write(dir.join(SERVER_FILE), format!("{url}\n{when}\n"))
        .map_err(|e| anyhow!("cannot write the server setting: {:?}", e.kind()))
}

/// The client id of the account this data dir last synced with, if known.
pub fn read_last_client(dir: &Path) -> Option<uuid::Uuid> {
    let s = std::fs::read_to_string(dir.join(LAST_CLIENT_FILE)).ok()?;
    uuid::Uuid::parse_str(s.trim()).ok()
}

/// Best effort: the sync already happened, so a failure only warns.
pub fn write_last_client(dir: &Path, id: uuid::Uuid) {
    if let Err(e) = std::fs::write(dir.join(LAST_CLIENT_FILE), id.to_string()) {
        eprintln!("warning: cannot write {LAST_CLIENT_FILE}: {:?}", e.kind());
    }
}

/// `last_account.json`: the account this device last signed in to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastAccount {
    /// Absent when the server sent none (a 0.5 server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<uuid::Uuid>,
    pub email: String,
}

pub fn read_last_account(dir: &Path) -> Option<LastAccount> {
    let text = std::fs::read_to_string(dir.join(LAST_ACCOUNT_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Best effort, like [`write_last_client`].
pub fn write_last_account(dir: &Path, a: &LastAccount) {
    let written = serde_json::to_string(a)
        .map_err(|e| anyhow!("{e}"))
        .and_then(|t| write_private(dir, LAST_ACCOUNT_FILE, "last account file", &t));
    if let Err(e) = written {
        eprintln!("warning: {e}");
    }
}

pub fn create_data_dir(dir: &Path) -> Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir).context("cannot create the data dir")
}

/// Writes `contents` to `dir/name`, readable by the owner only (0600 on
/// unix): a temporary file first, then renamed over the old one, so a crash
/// never leaves half a file. Errors name `what` and the error kind, never
/// the contents.
pub fn write_private(dir: &Path, name: &str, what: &str, contents: &str) -> Result<()> {
    create_data_dir(dir)?;
    let path = dir.join(name);
    let tmp = dir.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
    let cannot = |e: std::io::Error| anyhow!("cannot write the {what}: {:?}", e.kind());
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let written = (|| {
        let mut f = opts.open(&tmp)?;
        std::io::Write::write_all(&mut f, contents.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(cannot(e));
    }
    Ok(())
}

/// `account.json`: who this device is signed in as. No secrets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountFile {
    pub server: String,
    pub email: String,
    pub client_id: uuid::Uuid,
    pub key_format: u8,
}

pub fn read_account(dir: &Path) -> Option<AccountFile> {
    let text = std::fs::read_to_string(dir.join(ACCOUNT_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_account(dir: &Path, a: &AccountFile) -> Result<()> {
    let text = serde_json::to_string_pretty(a)?;
    write_private(dir, ACCOUNT_FILE, "account file", &text)
}

/// The saved session, if this device is signed in.
pub fn read_session(dir: &Path) -> Result<Option<Session>> {
    match std::fs::read_to_string(dir.join(SESSION_FILE)) {
        Ok(s) => Session::new(s.trim().to_string())
            .map(Some)
            .map_err(|_| anyhow!("{SESSION_FILE} is damaged: run `velvet login`")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => bail!("could not read {SESSION_FILE}: {:?}", e.kind()),
    }
}

pub fn write_session(dir: &Path, s: &Session) -> Result<()> {
    write_private(dir, SESSION_FILE, "session file", s.as_str())
}

/// The saved encryption key, if any.
pub fn read_encryption_key(dir: &Path) -> Result<Option<EncryptionKey>> {
    match std::fs::read_to_string(dir.join(ENCRYPTION_KEY_FILE)) {
        Ok(s) => parse_key(&s)
            .map(|p| Some(p.key))
            .map_err(|_| anyhow!("{ENCRYPTION_KEY_FILE} is damaged")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => bail!("could not read {ENCRYPTION_KEY_FILE}: {:?}", e.kind()),
    }
}

pub fn write_encryption_key(dir: &Path, key: &EncryptionKey) -> Result<()> {
    write_private(
        dir,
        ENCRYPTION_KEY_FILE,
        "encryption key file",
        &key.to_raw(),
    )
}

/// `taskwarrior.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskwarriorFile {
    pub token_id: i64,
}

/// The token `velvet taskwarrior` made last, if known.
pub fn read_taskwarrior(dir: &Path) -> Option<TaskwarriorFile> {
    let text = std::fs::read_to_string(dir.join(TASKWARRIOR_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_taskwarrior(dir: &Path, t: &TaskwarriorFile) -> Result<()> {
    let text = serde_json::to_string(t)?;
    write_private(dir, TASKWARRIOR_FILE, "Taskwarrior file", &text)
}

/// Deletes `dir/name`; whether it was there.
pub fn remove(dir: &Path, name: &str) -> Result<bool> {
    match std::fs::remove_file(dir.join(name)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => bail!("cannot delete {name}: {:?}", e.kind()),
    }
}

/// A key rotation's new key, kept until the commit's outcome is known:
/// `{client_id, old_client_id, key}`, the key's raw string.
pub use velvet_core::rotation::PendingKey;

pub fn write_pending_key(dir: &Path, p: &PendingKey) -> Result<()> {
    let text = serde_json::to_string(p)?;
    write_private(dir, PENDING_KEY_FILE, "pending key file", &text)
}

/// The pending key file exists but isn't a pending key. Never holds its
/// contents.
#[derive(Debug)]
pub struct DamagedPendingKey;

impl std::fmt::Display for DamagedPendingKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the pending key file is damaged: {PENDING_KEY_FILE} can't be read as a new key"
        )
    }
}

impl std::error::Error for DamagedPendingKey {}

/// Whether `e` (from [`read_pending_key`]) is a [`DamagedPendingKey`].
pub fn is_damaged_pending_key(e: &anyhow::Error) -> bool {
    e.downcast_ref::<DamagedPendingKey>().is_some()
}

/// Moves the pending key file to `encryption.key.pending.damaged` (or
/// `.damaged.2`, ... if that exists): it may hold the only copy of a key, so
/// it is never deleted. Returns the new name.
pub fn set_pending_key_aside(dir: &Path) -> Result<String> {
    let from = dir.join(PENDING_KEY_FILE);
    for n in 1.. {
        let name = match n {
            1 => format!("{PENDING_KEY_FILE}.damaged"),
            n => format!("{PENDING_KEY_FILE}.damaged.{n}"),
        };
        let to = dir.join(&name);
        if to.exists() {
            continue;
        }
        std::fs::rename(&from, &to)
            .map_err(|e| anyhow!("cannot move {PENDING_KEY_FILE} aside: {:?}", e.kind()))?;
        return Ok(name);
    }
    unreachable!("the loop only ends by returning")
}

/// The pending rotation key, if any. A damaged file is an error
/// ([`DamagedPendingKey`]) that never shows its contents.
pub fn read_pending_key(dir: &Path) -> Result<Option<PendingKey>> {
    let text = match std::fs::read_to_string(dir.join(PENDING_KEY_FILE)) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => bail!("could not read {PENDING_KEY_FILE}: {:?}", e.kind()),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| anyhow::Error::new(DamagedPendingKey))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_key_file_round_trips_and_reads_the_old_format() {
        let dir = tempfile::tempdir().unwrap();
        let p = PendingKey {
            client_id: uuid::Uuid::new_v4(),
            old_client_id: uuid::Uuid::new_v4(),
            key: EncryptionKey::generate(),
        };
        write_pending_key(dir.path(), &p).unwrap();
        assert_eq!(read_pending_key(dir.path()).unwrap(), Some(p.clone()));
        // The format earlier versions wrote.
        let old = format!(
            r#"{{"client_id":"{}","old_client_id":"{}","key":"{}"}}"#,
            p.client_id,
            p.old_client_id,
            p.key.to_raw()
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(PENDING_KEY_FILE)).unwrap(),
            old
        );
        std::fs::write(dir.path().join(PENDING_KEY_FILE), &old).unwrap();
        assert_eq!(read_pending_key(dir.path()).unwrap(), Some(p.clone()));
        // A damaged file says so without its contents.
        std::fs::write(
            dir.path().join(PENDING_KEY_FILE),
            old.replace(&p.key.to_raw(), "x"),
        )
        .unwrap();
        let e = read_pending_key(dir.path()).unwrap_err();
        assert!(is_damaged_pending_key(&e));
    }
}
