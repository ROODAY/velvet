//! Signing in (`prio login`), syncing through the session, signing out.
//!
//! Secrets never reach a message: the session token stays in
//! `session.token` (or `PRIO_TOKEN`), the key in `encryption.key` (or
//! `PRIO_KEY`), and every sync error the core returns is already redacted.

use crate::files::{self, AccountFile, read_last_client, read_server, write_last_client};
use crate::{host_of, print_json, prompt};
use anyhow::{Result, anyhow, bail};
use chrono::Utc;
use prio_core::PrioError;
use prio_core::account::{AccountApi, ReqwestHttp, SignedIn};
use prio_core::engine::Engine;
use prio_core::join::JoinMode;
use prio_core::key::{EncryptionKey, KeyFormat, parse_key};
use prio_core::sync::{
    KeyCheck, ServerProbe, ServerUrl, Session, SyncConfig, SyncOutcome, check_key,
    check_moved_session, probe, session_url,
};
use std::path::Path;
use uuid::Uuid;

const SAVE_THESE: &str =
    "Save these in your password manager. Without them, nobody can recover your tasks.";
const CONFIRM_OR_PASSWORD: &str =
    "Couldn't sign in. Check your password, or confirm your email first.";
const SIGNED_OUT: &str = "Signed out. Sign in again to keep syncing. Run `prio login`.";
const NO_ACCOUNT_READ: &str =
    "set PRIO_CLIENT_ID and PRIO_KEY_FORMAT, or give the token the account:read scope";
/// The task database files `logout --remove-data` deletes, beside the
/// settings: the engine's SQLite files (and a wipe's backups) and its
/// pending-upload marker.
const DATABASE_FILES: [&str; 9] = [
    "taskchampion.sqlite3",
    "taskchampion.sqlite3-wal",
    "taskchampion.sqlite3-shm",
    "taskchampion.sqlite3-journal",
    "taskchampion.sqlite3.prio-wipe-bak",
    "taskchampion.sqlite3-wal.prio-wipe-bak",
    "taskchampion.sqlite3-shm.prio-wipe-bak",
    "taskchampion.sqlite3-journal.prio-wipe-bak",
    "upload-pending.json",
];

fn api(server: &ServerUrl) -> Result<AccountApi<ReqwestHttp>> {
    Ok(AccountApi::new(server.clone(), ReqwestHttp::new()?))
}

/// `prio CLI on <computer name>`, at most 100 characters.
pub fn default_device_name() -> String {
    let host = ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| "this computer".to_string());
    format!("prio CLI on {host}").chars().take(100).collect()
}

/// What a wrong-credentials answer says: the spec's sentence when the
/// server requires confirmed addresses (an unconfirmed one can't sign in
/// either), else the server's own message.
pub fn wrong_credentials_text(email_confirmation: bool, server_message: &str) -> String {
    if email_confirmation {
        CONFIRM_OR_PASSWORD.to_string()
    } else {
        server_message.to_string()
    }
}

/// "N changes from this device were added after the key change."
pub fn changes_added(n: usize) -> String {
    if n == 1 {
        "1 change from this device was added after the key change.".to_string()
    } else {
        format!("{n} changes from this device were added after the key change.")
    }
}

/// How `prio login` treats this device's tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginMode {
    Upload,
    Join(JoinMode),
}

pub struct LoginArgs {
    pub server: Option<String>,
    pub email: Option<String>,
    pub key_stdin: bool,
    pub device_name: Option<String>,
    pub mode: Option<LoginMode>,
}

/// The server for `prio login` without `--server`: the saved one.
fn saved_server(dir: &Path) -> Option<ServerUrl> {
    read_server(dir)
        .map(|s| s.url)
        .or_else(|| files::read_account(dir).and_then(|a| ServerUrl::parse(&a.server).ok()))
}

/// The error for a failed `login` call.
async fn login_error(api: &AccountApi<ReqwestHttp>, e: PrioError) -> anyhow::Error {
    match e {
        PrioError::Account { code, message, .. } if code == "wrong_credentials" => {
            let confirm = api.info().await.is_ok_and(|i| i.email_confirmation);
            anyhow!(wrong_credentials_text(confirm, &message))
        }
        PrioError::Account { code, .. } if code.starts_with("http_") => {
            anyhow!("That address isn't a Prio server.")
        }
        PrioError::SyncUnreachable(_) => anyhow!("Couldn't reach that address."),
        e => e.into(),
    }
}

pub async fn login(engine: &Engine, dir: &Path, json: bool, args: LoginArgs) -> Result<()> {
    let server = match &args.server {
        Some(s) => ServerUrl::parse(s)?,
        None => saved_server(dir)
            .ok_or_else(|| anyhow!("no server set: run `prio login --server <url>`"))?,
    };
    let email = match &args.email {
        Some(e) => e.trim().to_string(),
        None => prompt::line("Email: ")?,
    };
    let password = prompt::secret("Password: ")?;
    let device = args.device_name.clone().unwrap_or_else(default_device_name);
    let api = api(&server)?;
    let signed = match api.login(&email, &password, &device).await {
        Ok(s) => s,
        Err(e) => return Err(login_error(&api, e).await),
    };
    let session = signed.session.clone();
    match signed_in(engine, dir, json, &args, &server, &email, signed).await {
        Ok(()) => Ok(()),
        Err(e) => {
            // Nothing was saved: don't leave the new session behind.
            let _ = api.logout(&session).await;
            Err(e)
        }
    }
}

/// Where the key for a sign-in came from.
enum KeySource {
    /// Given (env, prompt) or already on this device.
    Given,
    /// The legacy `sync.key` (deleted once the sign-in succeeds).
    Legacy,
    /// Generated for an account with no data: its words are shown.
    Generated,
}

/// The key for `signed`'s account: `PRIO_KEY`, a legacy `sync.key` or a
/// saved key of the same client id, else the prompt.
fn pick_key(dir: &Path, args: &LoginArgs, signed: &SignedIn) -> Result<(EncryptionKey, KeySource)> {
    let for_account = |text: &str| -> Result<EncryptionKey> {
        let parsed = parse_key(text)?;
        match parsed.legacy_client_id {
            Some(id) if id != signed.client_id => {
                bail!("This prio1 key belongs to another account.")
            }
            _ => Ok(parsed.key),
        }
    };
    if let Some(k) = env("PRIO_KEY") {
        return Ok((for_account(&k)?, KeySource::Given));
    }
    if let Ok(text) = files::read_key_file(dir)
        && let Ok(parsed) = parse_key(&text)
        && parsed.legacy_client_id == Some(signed.client_id)
    {
        return Ok((parsed.key, KeySource::Legacy));
    }
    if files::read_account(dir).is_some_and(|a| a.client_id == signed.client_id)
        && let Some(key) = files::read_encryption_key(dir)?
    {
        return Ok((key, KeySource::Given));
    }
    let label = "Encryption key (24 words or the key; empty for a new account): ";
    let answer = if args.key_stdin {
        prompt::stdin_secret(label)?
    } else {
        prompt::secret(label)?
    };
    if answer.trim().is_empty() {
        return Ok((EncryptionKey::generate(), KeySource::Generated));
    }
    Ok((for_account(&answer)?, KeySource::Given))
}

async fn signed_in(
    engine: &Engine,
    dir: &Path,
    json: bool,
    args: &LoginArgs,
    server: &ServerUrl,
    email: &str,
    signed: SignedIn,
) -> Result<()> {
    let client_id = signed.client_id;
    let (key, source) = pick_key(dir, args, &signed)?;
    let cfg = SyncConfig::session(
        server,
        &signed.session,
        client_id,
        &key,
        signed.key_format,
        false,
    );
    let generated = matches!(source, KeySource::Generated);
    let found = match check_key(&cfg).await {
        Ok(KeyCheck::NoData) => KeyCheck::NoData,
        // An empty answer makes a key only for an account with no data.
        Ok(KeyCheck::Unlocks) | Err(PrioError::WrongKey) if generated => {
            bail!("This account already has tasks: enter its 24 words or its key.")
        }
        Ok(found) => found,
        Err(e @ PrioError::SyncRejected(_)) => {
            return Err(rejected_why(server, &signed.session, client_id, e).await);
        }
        Err(e) => return Err(e.into()),
    };
    let words = generated.then(|| key.to_words());
    if let Some(w) = &words
        && !json
    {
        println!("{SAVE_THESE}");
        println!();
        println!("{w}");
        println!();
    }

    let last = read_last_client(dir);
    let account = files::read_account(dir);
    let here = server.as_str();
    let mismatch = || {
        anyhow!(
            "This server's tasks don't match this device's. Run `prio login --server {here} --rejoin` (keeps this device's changes) or `prio login --server {here} --keep-server`."
        )
    };
    let no_data = || {
        anyhow!(
            "This server has no tasks for your account. Run `prio login --server {here} --upload` to upload this device's tasks."
        )
    };
    let explain = |e: PrioError| match e {
        PrioError::HistoryMismatch(_) => mismatch(),
        PrioError::UnknownAccount(_) => no_data(),
        e => explain_session(e, &format!("prio login --server {here} --keep-server")),
    };
    if args.mode != Some(LoginMode::Upload)
        && args.mode != Some(LoginMode::Join(JoinMode::KeepRemote))
    {
        refuse_if_upload_pending(
            engine,
            server,
            &format!("prio login --server {here} --keep-server"),
        )
        .await?;
    }
    // A sign-in after another device replaced the key: same account, new id.
    let rotated = account.as_ref().is_some_and(|a| {
        a.client_id != client_id
            && a.email.eq_ignore_ascii_case(email)
            && ServerUrl::parse(&a.server).is_ok_and(|s| s == *server)
    });
    let mut applied = 0;
    let outcome = match args.mode {
        Some(LoginMode::Upload) => {
            let pending = engine.pending_upload().await?;
            if pending.as_deref() != Some(here)
                && probe(&session_url(server, &signed.session), client_id).await
                    == ServerProbe::HasData
            {
                bail!(
                    "This server already has your account's tasks: run `prio login` without `--upload`."
                );
            }
            engine.upload_to_server(cfg).await.map_err(explain)?
        }
        Some(LoginMode::Join(JoinMode::Rejoin)) => {
            let out = engine.rejoin(cfg).await.map_err(explain)?;
            applied = out.applied;
            SyncOutcome {
                changed: out.changed,
                sent: false,
            }
        }
        Some(LoginMode::Join(mode)) => engine.join(cfg, last, Some(mode)).await.map_err(explain)?,
        None if last == Some(client_id) => {
            // This replica synced this account before; a server without
            // its data needs the upload, not a sync.
            if found == KeyCheck::NoData {
                return Err(no_data());
            }
            engine.join(cfg, last, None).await.map_err(explain)?
        }
        None if rotated => {
            let out = engine.rejoin(cfg).await.map_err(explain)?;
            applied = out.applied;
            SyncOutcome {
                changed: out.changed,
                sent: false,
            }
        }
        None => {
            if engine.check_join(cfg.clone(), last).await?.ask {
                bail!(
                    "This account already has tasks and so does this device: rerun `prio login` with --merge, --keep-local (replaces the tasks on the server and your other devices) or --keep-server (discards this device's tasks)."
                );
            }
            engine.join(cfg, last, None).await.map_err(explain)?
        }
    };

    // Saved only now, after the join succeeded.
    files::write_session(dir, &signed.session)?;
    files::write_encryption_key(dir, &key)?;
    files::write_account(
        dir,
        &AccountFile {
            server: server.as_str().to_string(),
            email: email.to_string(),
            client_id,
            key_format: signed.key_format as u8,
        },
    )?;
    files::write_server(dir, server, Some(Utc::now()))?;
    write_last_client(dir, client_id);
    if matches!(source, KeySource::Legacy) {
        // encryption.key holds the same secret now.
        files::remove(dir, files::KEY_FILE)?;
    }
    if json {
        let mut v = serde_json::json!({
            "email": email,
            "server": server.as_str(),
            "changed": outcome.changed,
            "applied": applied,
        });
        if let Some(w) = words {
            v["words"] = serde_json::json!(w);
        }
        return print_json(&v);
    }
    if applied > 0 {
        println!("{}", changes_added(applied));
    }
    println!("Signed in as {email} on {}.", host_of(server));
    Ok(())
}

/// The CLI's words for a core error on the session route. `keep_server` is
/// the command that takes the server's tasks instead of a pending upload.
pub fn explain_session(e: PrioError, keep_server: &str) -> anyhow::Error {
    match e {
        PrioError::UploadPending(url) => anyhow!(
            "This device's upload to {url} hasn't finished. Run `prio login --server {url} --upload` to retry it, or `{keep_server}` to use this server's tasks instead (this device's tasks are replaced)."
        ),
        e => e.into(),
    }
}

/// Refuses, before anything changes, to sync `server` while an upload to
/// another server is unfinished.
async fn refuse_if_upload_pending(engine: &Engine, server: &ServerUrl, keep: &str) -> Result<()> {
    match engine.pending_upload().await? {
        Some(p) if p != server.as_str() => Err(explain_session(PrioError::UploadPending(p), keep)),
        _ => Ok(()),
    }
}

/// A non-empty environment variable.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// What a session sync needs.
pub struct SessionSync {
    server: ServerUrl,
    session: Session,
    client_id: Uuid,
    format: KeyFormat,
    key: EncryptionKey,
    /// From `PRIO_TOKEN`: nothing about the session is saved or deleted.
    from_env: bool,
    /// When the server was last asked whether it moved.
    checked: Option<chrono::DateTime<Utc>>,
}

/// The session to sync with, if there is one: `PRIO_TOKEN`, else
/// `session.token`. With `PRIO_TOKEN` the server is `PRIO_SERVER` and the
/// account `PRIO_CLIENT_ID` and `PRIO_KEY_FORMAT`, else the files, else
/// `me`. The key is `PRIO_KEY`, else `encryption.key`.
pub async fn session_sync(dir: &Path) -> Result<Option<SessionSync>> {
    let (session, from_env) = match env("PRIO_TOKEN") {
        Some(t) => (
            Session::new(t.trim().to_string())
                .map_err(|_| anyhow!("PRIO_TOKEN isn't a valid token"))?,
            true,
        ),
        None => match files::read_session(dir)? {
            Some(s) => (s, false),
            None => return Ok(None),
        },
    };
    let account = files::read_account(dir);
    let setting = read_server(dir);
    let env_server = if from_env { env("PRIO_SERVER") } else { None };
    let (server, checked) = match (env_server, setting) {
        (Some(s), _) => (ServerUrl::parse(s.trim())?, None),
        (None, Some(s)) => (s.url, s.checked),
        (None, None) => match &account {
            Some(a) => (ServerUrl::parse(&a.server)?, None),
            None => bail!("no server set: set PRIO_SERVER, or run `prio login --server <url>`"),
        },
    };
    let from_vars = if from_env {
        match (env("PRIO_CLIENT_ID"), env("PRIO_KEY_FORMAT")) {
            (Some(id), Some(f)) => {
                let id = Uuid::parse_str(id.trim())
                    .map_err(|_| anyhow!("PRIO_CLIENT_ID isn't a client id"))?;
                let f = f
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .and_then(|n| KeyFormat::from_u8(n).ok())
                    .ok_or_else(|| anyhow!("PRIO_KEY_FORMAT must be 1 or 2"))?;
                Some((id, f))
            }
            _ => None,
        }
    } else {
        None
    };
    let (client_id, format) = match (from_vars, &account) {
        (Some(v), _) => v,
        (None, Some(a)) => (a.client_id, KeyFormat::from_u8(a.key_format)?),
        (None, None) => match api(&server)?.me(&session).await {
            Ok(me) => (me.client_id, KeyFormat::from_u8(me.key_format)?),
            Err(PrioError::Account { code, .. }) if code == "missing_scope" => {
                bail!(NO_ACCOUNT_READ)
            }
            Err(PrioError::SignedOut) => bail!(SIGNED_OUT),
            Err(e) => return Err(e.into()),
        },
    };
    let key = match env("PRIO_KEY") {
        Some(k) => parse_key(&k)?.key,
        None => files::read_encryption_key(dir)?.ok_or_else(|| {
            anyhow!("No encryption key on this device. Run `prio login`, or set PRIO_KEY.")
        })?,
    };
    Ok(Some(SessionSync {
        server,
        session,
        client_id,
        format,
        key,
        from_env,
        checked,
    }))
}

/// `prio sync` on a signed-in device, `--rejoin` or `--keep-server`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    Plain,
    Rejoin,
    KeepServer,
}

/// Syncs the session route. First asks whether the server moved, if that
/// was last done over a day ago or the last sync failed.
pub async fn sync(
    engine: &Engine,
    dir: &Path,
    json: bool,
    mut s: SessionSync,
    mode: SyncMode,
) -> Result<()> {
    let last = read_last_client(dir);
    if mode != SyncMode::KeepServer
        && let Some(last) = last
        && last != s.client_id
    {
        bail!(
            "This device last synced with another account. Run `prio login` to choose which tasks to keep."
        );
    }
    let now = Utc::now();
    let due = s
        .checked
        .is_none_or(|t| t > now || now - t > chrono::Duration::days(1));
    if due {
        // An error means "couldn't ask", not "moved": it neither moves nor
        // marks the check done.
        if let Ok(found) = check_moved_session(&s.server, &s.session, s.client_id).await {
            if let Some(new) = found {
                eprintln!(
                    "Your server moved to {}. Prio now syncs there.",
                    host_of(&new)
                );
                s.server = new;
                if !s.from_env
                    && let Some(mut a) = files::read_account(dir)
                {
                    a.server = s.server.as_str().to_string();
                    files::write_account(dir, &a)?;
                }
            }
            s.checked = Some(now);
        }
    }
    if !s.from_env {
        files::write_server(dir, &s.server, s.checked)?;
    }
    let cfg = SyncConfig::session(&s.server, &s.session, s.client_id, &s.key, s.format, false);
    let result = match mode {
        SyncMode::Plain => engine.sync(cfg).await.map(|o| (o, 0)),
        SyncMode::Rejoin => engine.rejoin(cfg).await.map(|o| {
            (
                SyncOutcome {
                    changed: o.changed,
                    sent: false,
                },
                o.applied,
            )
        }),
        SyncMode::KeepServer => engine
            .join(cfg, last, Some(JoinMode::KeepRemote))
            .await
            .map(|o| (o, 0)),
    };
    let (outcome, applied) = match result {
        Ok(o) => o,
        Err(e) => {
            if !s.from_env {
                // Ask again next time.
                let _ = files::write_server(dir, &s.server, None);
            }
            return Err(sync_error(dir, &s, e).await);
        }
    };
    write_last_client(dir, s.client_id);
    if json {
        return print_json(&serde_json::json!({
            "changed": outcome.changed,
            "sent": outcome.sent,
            "applied": applied,
        }));
    }
    if applied > 0 {
        println!("{}", changes_added(applied));
    }
    println!("{}", crate::sync_summary(&outcome));
    Ok(())
}

/// The CLI's words for a failed session sync.
async fn sync_error(dir: &Path, s: &SessionSync, e: PrioError) -> anyhow::Error {
    match e {
        PrioError::SignedOut => {
            if !s.from_env {
                // The key and the tasks stay.
                if let Err(e) = files::remove(dir, files::SESSION_FILE) {
                    eprintln!("warning: {e}");
                }
            }
            anyhow!(SIGNED_OUT)
        }
        PrioError::RotationInProgress => anyhow!(
            "{e} If you started it on this device, run `prio key rotate` again or `prio key rotate --abort`."
        ),
        PrioError::SyncRejected(_) => rejected_why(&s.server, &s.session, s.client_id, e).await,
        PrioError::HistoryMismatch(_) => anyhow!(
            "This server's tasks don't match this device's. Run `prio sync --rejoin` (keeps this device's changes) or `prio sync --keep-server`."
        ),
        PrioError::UnknownAccount(_) => anyhow!(
            "This server has no tasks for your account. Run `prio login --server {} --upload` to upload this device's tasks.",
            s.server
        ),
        e => explain_session(e, "prio sync --keep-server"),
    }
}

/// Why the session route refused: asks `me`.
async fn rejected_why(
    server: &ServerUrl,
    session: &Session,
    client_id: Uuid,
    e: PrioError,
) -> anyhow::Error {
    let me = match api(server) {
        Ok(api) => api.me(session).await,
        Err(_) => return e.into(),
    };
    match me {
        Ok(me) if me.client_id != client_id => anyhow!(
            "This account's encryption key was replaced. Run `prio login` with the new key."
        ),
        Ok(me) if !me.email_verified => PrioError::EmailUnconfirmed.into(),
        Err(PrioError::EmailUnconfirmed) => PrioError::EmailUnconfirmed.into(),
        Err(PrioError::Account { code, .. }) if code == "account_disabled" => {
            anyhow!("This account is disabled. Ask the server's operator.")
        }
        _ => e.into(),
    }
}

/// `prio logout [--remove-data] [--yes]`.
pub async fn logout(dir: &Path, json: bool, remove_data: bool, yes: bool) -> Result<()> {
    if remove_data
        && !prompt::confirm(
            "Remove this device's tasks and encryption key? Tasks that haven't synced are lost.",
            yes,
        )?
    {
        bail!("Nothing was removed. To remove this device's data, confirm, or pass `--yes`.");
    }
    let session = files::read_session(dir).ok().flatten();
    let had_session = dir.join(files::SESSION_FILE).exists();
    if let Some(session) = &session {
        match saved_server(dir) {
            Some(server) => match api(&server)?.logout(session).await {
                Ok(()) | Err(PrioError::SignedOut) => {}
                Err(e) => eprintln!(
                    "warning: couldn't revoke this device's session on the server ({e}); it's removed from this device"
                ),
            },
            None => {
                eprintln!("warning: no server set; the session is removed from this device only")
            }
        }
    }
    let mut removed = Vec::new();
    if files::remove(dir, files::SESSION_FILE)? && remove_data {
        removed.push(files::SESSION_FILE);
    }
    if remove_data {
        for f in [
            files::ENCRYPTION_KEY_FILE,
            files::KEY_FILE,
            files::ACCOUNT_FILE,
            files::LAST_CLIENT_FILE,
            files::SERVER_FILE,
        ]
        .into_iter()
        .chain(DATABASE_FILES)
        {
            if files::remove(dir, f)? {
                removed.push(f);
            }
        }
    }
    if json {
        return print_json(&serde_json::json!({
            "signed_out": had_session,
            "removed": removed,
        }));
    }
    if had_session {
        println!("Signed out.");
    } else {
        println!("This device wasn't signed in.");
    }
    if remove_data {
        if removed.is_empty() {
            println!("Nothing else to remove.");
        } else {
            println!("Removed: {}", removed.join(", "));
        }
    }
    Ok(())
}

/// The error for `prio server <url>` on a signed-in device.
pub fn server_change_refused(dir: &Path) -> Option<anyhow::Error> {
    if !dir.join(files::SESSION_FILE).exists() {
        return None;
    }
    let host = saved_server(dir)
        .map(|s| host_of(&s).to_string())
        .unwrap_or_else(|| "a server".to_string());
    Some(anyhow!(
        "You're signed in to {host}. To use another server, run `prio login --server <url>` (add `--upload` to upload this device's tasks to an empty account)."
    ))
}

/// The server `prio server` shows: the setting, else the account's.
pub fn shown_server(dir: &Path) -> Option<ServerUrl> {
    saved_server(dir)
}

/// The client id `key-info` shows: the account's, else the legacy key's.
pub fn shown_client_id(dir: &Path) -> Result<Uuid> {
    if let Some(a) = files::read_account(dir) {
        return Ok(a.client_id);
    }
    let text = files::read_key_file(dir)?;
    Ok(prio_core::sync::SyncKey::decode(&text)?.client_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_credentials_wording_follows_info() {
        let server = "The email address or password is wrong.";
        assert_eq!(wrong_credentials_text(true, server), CONFIRM_OR_PASSWORD);
        assert_eq!(
            CONFIRM_OR_PASSWORD,
            "Couldn't sign in. Check your password, or confirm your email first."
        );
        assert_eq!(wrong_credentials_text(false, server), server);
    }

    #[test]
    fn changes_added_counts() {
        assert_eq!(
            changes_added(1),
            "1 change from this device was added after the key change."
        );
        assert_eq!(
            changes_added(3),
            "3 changes from this device were added after the key change."
        );
    }

    #[test]
    fn device_name_is_at_most_100_characters() {
        let name = default_device_name();
        assert!(name.starts_with("prio CLI on "), "{name}");
        assert!(name.chars().count() <= 100);
    }
}
