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
use prio_core::account::{AccountApi, ReqwestHttp, SignedIn, TokenExpiry};
use prio_core::engine::Engine;
use prio_core::join::JoinMode;
use prio_core::key::{EncryptionKey, KeyFormat, parse_key};
use prio_core::pairing::PairCode;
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
    /// The key, already known (a pairing code's, a legacy link's `prio1:`).
    pub key: Option<String>,
    /// Signed in with a pairing code (`prio join`), which works once.
    pub paired: bool,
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
    if args.key_stdin {
        // The key comes on stdin, so nothing else may: the password is read
        // from the terminal (stdin only when there is none, its first line).
        if prompt::stdin_is_terminal() {
            bail!(
                "--key-stdin reads the key from piped stdin. Without a pipe, leave it out and type the key at the hidden prompt."
            );
        }
        if args.email.is_none() {
            bail!("--key-stdin needs --email.");
        }
    }
    let email = match &args.email {
        Some(e) => e.trim().to_string(),
        None => prompt::line("Email: ")?,
    };
    let password = if args.key_stdin {
        match prompt::tty_secret("Password: ")? {
            Some(p) => p,
            None => prompt::stdin_secret("Password: ")?,
        }
    } else {
        prompt::secret("Password: ")?
    };
    let device = args.device_name.clone().unwrap_or_else(default_device_name);
    let api = api(&server)?;
    let signed = match api.login(&email, &password, &device).await {
        Ok(s) => s,
        Err(e) => return Err(login_error(&api, e).await),
    };
    complete(engine, dir, json, &args, &server, &email, signed, &api).await
}

/// The rest of a sign-in (login or pairing) with the new session `signed`.
/// On failure nothing is saved and the session is revoked.
#[allow(clippy::too_many_arguments)]
async fn complete(
    engine: &Engine,
    dir: &Path,
    json: bool,
    args: &LoginArgs,
    server: &ServerUrl,
    email: &str,
    signed: SignedIn,
    api: &AccountApi<ReqwestHttp>,
) -> Result<()> {
    let session = signed.session.clone();
    match signed_in(engine, dir, json, args, server, email, signed).await {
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

/// The key for `signed`'s account: a preset one, `PRIO_KEY`, a legacy
/// `sync.key` or a saved key of the same client id, else the prompt.
fn pick_key(
    dir: &Path,
    args: &LoginArgs,
    server: &ServerUrl,
    email: &str,
    signed: &SignedIn,
) -> Result<(EncryptionKey, KeySource)> {
    let for_account = |text: &str| -> Result<EncryptionKey> {
        let parsed = parse_key(text).map_err(|e| {
            // A pairing code pasted where the key goes: the core says so,
            // the CLI says what to run.
            let pair = text
                .trim()
                .get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case("prio://"));
            if pair {
                anyhow!("{e}. Run `prio join <code>` instead.")
            } else {
                e.into()
            }
        })?;
        match parsed.legacy_client_id {
            Some(id) if id != signed.client_id => {
                bail!("This prio1 key belongs to another account.")
            }
            _ => Ok(parsed.key),
        }
    };
    if let Some(k) = &args.key {
        return Ok((for_account(k)?, KeySource::Given));
    }
    // A `prio key rotate` whose commit went through unnoticed.
    if let Ok(Some(p)) = files::read_pending_key(dir)
        && p.client_id == signed.client_id
    {
        return Ok((p.key, KeySource::Given));
    }
    if let Some(k) = env("PRIO_KEY") {
        return Ok((for_account(&k)?, KeySource::Given));
    }
    if let Ok(text) = files::read_key_file(dir)
        && let Ok(parsed) = parse_key(&text)
        && parsed.legacy_client_id == Some(signed.client_id)
    {
        return Ok((parsed.key, KeySource::Legacy));
    }
    let account = files::read_account(dir);
    if account
        .as_ref()
        .is_some_and(|a| a.client_id == signed.client_id)
        && let Some(key) = files::read_encryption_key(dir)?
    {
        return Ok((key, KeySource::Given));
    }
    if account.is_some_and(|a| a.client_id != signed.client_id && same_account(&a, server, email)) {
        eprintln!(
            "This account's encryption key was replaced on another device: enter the new one."
        );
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
    let (key, source) = pick_key(dir, args, server, email, &signed)?;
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
    // A rejoin refused because the account holds other tasks: the other
    // choices, with no rejoin to recommend.
    let other_tasks = || anyhow!(other_tasks_question(args.paired));
    let explain = |e: PrioError| match e {
        e if prio_core::rejoin::is_other_tasks(&e) => other_tasks(),
        e if prio_core::rejoin::is_no_tasks(&e) => no_data(),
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
    let rotated = account
        .as_ref()
        .is_some_and(|a| a.client_id != client_id && same_account(a, server, email));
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
            // A device that synced this server under another client id may
            // hold the same tasks under a replaced key: always ask then,
            // even when every task id is already on the server (the join
            // would otherwise go ahead without the conflict check).
            let here_before = synced_here(dir, server, last);
            let replaced =
                here_before && last.is_some_and(|l| l != client_id) && found == KeyCheck::Unlocks;
            if replaced || engine.check_join(cfg.clone(), last).await?.ask {
                return Err(anyhow!(if args.paired {
                    join_question_paired(here_before)
                } else {
                    join_question(here_before)
                }));
            }
            engine.join(cfg, last, None).await.map_err(explain)?
        }
    };

    // Saved only now, after the join succeeded; the session last, so a
    // failure before it revokes a session nothing refers to.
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
    write_last_client(dir, client_id);
    files::write_session(dir, &signed.session)?;
    // A pending key is settled by the account's client id, unless that is
    // still the old one: then a commit may be in flight, and only an abort
    // makes it final (`prio sync` or `prio key rotate --abort`).
    // A pending key of another account (another server or email) is never
    // dropped: it may be the only copy of that account's new key.
    if let Ok(Some(p)) = files::read_pending_key(dir) {
        let outcome = pending_outcome(p.client_id, p.old_client_id, false, Some(client_id));
        let this_account = account
            .as_ref()
            .is_some_and(|a| same_account(a, server, email));
        let done = match outcome {
            PendingOutcome::Keep => Ok(()),
            PendingOutcome::Drop if !this_account => {
                files::set_pending_key_aside(dir).map(|name| {
                    eprintln!(
                        "The new key of a key replacement for another account was kept as {name}."
                    )
                })
            }
            _ => files::remove(dir, files::PENDING_KEY_FILE).map(|_| ()),
        };
        if let Err(e) = done {
            eprintln!("warning: {e}");
        }
    }
    // Signed in from here on: what's left only warns.
    if let Err(e) = files::write_server(dir, server, Some(Utc::now())) {
        eprintln!("warning: {e}");
    }
    if matches!(source, KeySource::Legacy) {
        // encryption.key holds the same secret now.
        if let Err(e) = files::remove(dir, files::KEY_FILE) {
            eprintln!("warning: {e}");
        }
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
    /// A pending key from `prio key rotate` was just adopted: the replica
    /// rejoins the new history.
    finish_rotation: bool,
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
    let setting = read_server(dir);
    let env_server = if from_env { env("PRIO_SERVER") } else { None };
    let (server, checked) = match (env_server, setting) {
        (Some(s), _) => (ServerUrl::parse(s.trim())?, None),
        (None, Some(s)) => (s.url, s.checked),
        (None, None) => match files::read_account(dir) {
            Some(a) => (ServerUrl::parse(&a.server)?, None),
            None => bail!("no server set: set PRIO_SERVER, or run `prio login --server <url>`"),
        },
    };
    // A `prio key rotate` that didn't learn its commit's outcome.
    let finish_rotation = !from_env && settle_for_sync(dir, &server, &session).await?;
    let account = files::read_account(dir);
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
            Err(PrioError::SignedOut) => {
                if !from_env {
                    files::remove(dir, files::SESSION_FILE)?;
                }
                bail!(SIGNED_OUT)
            }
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
        finish_rotation,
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
    let mode = if s.finish_rotation && mode == SyncMode::Plain {
        SyncMode::Rejoin
    } else {
        mode
    };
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
        // An unreachable server answers `None`, so the check is marked done
        // here; a sync that then fails clears the mark again (below).
        // Any error means "couldn't ask": it neither moves nor marks it done.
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
        e if prio_core::rejoin::is_other_tasks(&e) => anyhow!(
            "This account holds other tasks than the ones this device synced, so `--rejoin` would drop this device's tasks. Run `prio login --server {}` with {OTHER_CHOICES}.",
            s.server
        ),
        e if prio_core::rejoin::is_no_tasks(&e) => anyhow!(
            "This server has no tasks for your account. Run `prio login --server {} --upload` to upload this device's tasks.",
            s.server
        ),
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
    let Ok(api) = api(server) else {
        return e.into();
    };
    let me = match api.me(session).await {
        Ok(me) => me,
        Err(PrioError::EmailUnconfirmed) => return PrioError::EmailUnconfirmed.into(),
        Err(PrioError::Account { code, .. }) if code == "account_disabled" => {
            return anyhow!("This account is disabled. Ask the server's operator.");
        }
        // e.g. a token without account:read: nothing more to learn.
        Err(_) => return e.into(),
    };
    if me.client_id != client_id {
        return anyhow!(
            "This account's encryption key was replaced. Run `prio login` with the new key."
        );
    }
    // Unverified matters only where the server requires confirmation (on a
    // server without email every account is unverified).
    if !me.email_verified && api.info().await.is_ok_and(|i| i.email_confirmation) {
        return PrioError::EmailUnconfirmed.into();
    }
    let lacks_sync = api.sessions(session).await.is_ok_and(|all| {
        all.iter()
            .any(|s| s.current && !s.scopes.iter().any(|sc| sc == "sync"))
    });
    if lacks_sync {
        return anyhow!(
            "This token lacks the sync scope: create a token with the sync scope to sync."
        );
    }
    e.into()
}

/// Whether this device synced this server before (a `last_client_id`, and
/// the saved server or a legacy key's is this one): then the account's
/// tasks are likely this device's own, under a new key.
fn synced_here(dir: &Path, server: &ServerUrl, last: Option<Uuid>) -> bool {
    if last.is_none() {
        return false;
    }
    let legacy = files::read_key_file(dir)
        .ok()
        .and_then(|k| prio_core::sync::SyncKey::decode(&k).ok())
        .and_then(|k| ServerUrl::parse(&k.url).ok());
    read_server(dir).is_some_and(|s| s.url == *server) || legacy.is_some_and(|u| u == *server)
}

/// Whether `a` is the account `email` on `server`.
fn same_account(a: &AccountFile, server: &ServerUrl, email: &str) -> bool {
    a.email.eq_ignore_ascii_case(email) && ServerUrl::parse(&a.server).is_ok_and(|s| s == *server)
}

/// The question when both this device and the account have tasks.
/// `recommend_rejoin`: this device synced this server before.
pub fn join_question(recommend_rejoin: bool) -> String {
    question_with(recommend_rejoin, "Rerun `prio login`", "rerun `prio login`")
}

/// [`join_question`] after `prio join`: its pairing code is used up.
pub fn join_question_paired(recommend_rejoin: bool) -> String {
    let rerun = "make a new pairing code (this one is used up) and run `prio join <code>`";
    question_with(recommend_rejoin, &capitalized(rerun), rerun)
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

const OTHER_CHOICES: &str = "--merge (keeps both sides' tasks), --keep-local (replaces the tasks on the server and your other devices) or --keep-server (discards this device's tasks)";

/// The question after a rejoin was refused because the account holds none
/// of the tasks this device synced (another account, or this one deleted
/// and created again): the choices other than `--rejoin`. `paired`: after
/// `prio join`, whose code is used up.
pub fn other_tasks_question(paired: bool) -> String {
    let rerun = if paired {
        "Make a new pairing code (this one is used up) and run `prio join <code>`"
    } else {
        "Rerun `prio login`"
    };
    format!(
        "This account holds other tasks than the ones this device synced (it may have been deleted and created again), so `--rejoin` would drop this device's tasks. {rerun} with {OTHER_CHOICES}."
    )
}

fn question_with(recommend_rejoin: bool, rerun_cap: &str, rerun: &str) -> String {
    let rejoin = "--rejoin (same tasks under a new key: keeps this device's changes)";
    let rest = OTHER_CHOICES;
    if recommend_rejoin {
        format!(
            "This account already has tasks and so does this device, which synced with this server before: its key was probably replaced. {rerun_cap} with {rejoin} (recommended), or {rest}."
        )
    } else {
        format!(
            "This account already has tasks and so does this device: {rerun} with {rejoin}, {rest}."
        )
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
    let mut removed: Vec<String> = Vec::new();
    if files::remove(dir, files::SESSION_FILE)? && remove_data {
        removed.push(files::SESSION_FILE.to_string());
    }
    if remove_data {
        // The CLI's files, the engine's (its database, a wipe's backups and
        // marker, the pending-upload record), then the leftovers: pending
        // keys set aside and crashed writes' temporary files. Only this
        // directory, never below it.
        let leftovers: Vec<String> = match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| files::is_leftover(n))
                .collect(),
            Err(_) => Vec::new(),
        };
        let all = files::CLI_FILES
            .iter()
            .filter(|f| **f != files::SESSION_FILE)
            .map(|f| f.to_string())
            .chain(prio_core::engine::sqlite_data_files())
            .chain(leftovers);
        for f in all {
            if files::remove(dir, &f)? {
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

// ---- Pairing, the account, devices and tokens, the password, Taskwarrior,
// the key (show, rotate) and deleting the account.

const NOT_SIGNED_IN: &str = "Not signed in. Run `prio login`.";
const DEVICE_ONLY: &str =
    "This needs this device's own session (`prio login`), not an agent token: unset PRIO_TOKEN.";
const PAIR_WARNING: &str = "Anyone with this code can sign in as you and read your tasks for the next 10 minutes. Don't share it or screenshot it.";
const BARE_KEY: &str =
    "Use `prio login` with a key, or paste a pairing code from another device's Settings.";
const EXPORT_FIRST: &str = "Export your tasks first: `prio export > tasks.json`.";
const PAIR_SCOPE: &str = "A token with `pair` can set up devices, which is as strong as a device.";
const ROTATE_EXPLAIN: &str = "Replacing the encryption key protects future data only: anyone who synced with the old key keeps what they have. Your other devices are signed out, and each needs the new key to sign in again.";
/// The scopes a token can have (`deploy/server/README.md`).
pub const SCOPES: [&str; 6] = [
    "sync",
    "account:read",
    "devices:write",
    "tokens:write",
    "pair",
    "taskwarrior",
];

/// This device's session, for the account API: `PRIO_TOKEN` (its server is
/// `PRIO_SERVER`, else the saved one), else `session.token`.
struct Signed {
    server: ServerUrl,
    session: Session,
    from_env: bool,
    api: AccountApi<ReqwestHttp>,
}

fn signed(dir: &Path) -> Result<Signed> {
    let (session, from_env) = match env("PRIO_TOKEN") {
        Some(t) => (
            Session::new(t.trim().to_string())
                .map_err(|_| anyhow!("PRIO_TOKEN isn't a valid token"))?,
            true,
        ),
        None => match files::read_session(dir)? {
            Some(s) => (s, false),
            None => bail!(NOT_SIGNED_IN),
        },
    };
    let env_server = if from_env { env("PRIO_SERVER") } else { None };
    let server = match (env_server, saved_server(dir)) {
        (Some(s), _) => ServerUrl::parse(s.trim())?,
        (None, Some(s)) => s,
        (None, None) => {
            bail!("no server set: set PRIO_SERVER, or run `prio login --server <url>`")
        }
    };
    Ok(Signed {
        api: api(&server)?,
        server,
        session,
        from_env,
    })
}

impl Signed {
    /// The CLI's words for an account API (or sync) error. A sign-out
    /// deletes `session.token`; the key and the tasks stay.
    fn err(&self, dir: &Path, e: PrioError) -> anyhow::Error {
        match e {
            PrioError::SignedOut => {
                if !self.from_env
                    && let Err(e) = files::remove(dir, files::SESSION_FILE)
                {
                    eprintln!("warning: {e}");
                }
                anyhow!(SIGNED_OUT)
            }
            PrioError::Account { code, .. } if code == "device_required" => anyhow!(DEVICE_ONLY),
            e => e.into(),
        }
    }

    /// Password changes, key rotation and deletion need a device session.
    fn device_only(&self) -> Result<()> {
        if self.from_env {
            bail!(DEVICE_ONLY);
        }
        Ok(())
    }

    async fn me(&self, dir: &Path) -> Result<prio_core::account::Me> {
        self.api
            .me(&self.session)
            .await
            .map_err(|e| self.err(dir, e))
    }

    /// The account's client id and key format: `me`, else `account.json`.
    /// With `PRIO_TOKEN`: `me`, else `PRIO_CLIENT_ID` and `PRIO_KEY_FORMAT`.
    async fn client(&self, dir: &Path) -> Result<(Uuid, u8)> {
        let e = match self.api.me(&self.session).await {
            Ok(me) => return Ok((me.client_id, me.key_format)),
            Err(e) => e,
        };
        if matches!(e, PrioError::SignedOut) {
            return Err(self.err(dir, e));
        }
        if self.from_env {
            if let (Some(id), Some(f)) = (env("PRIO_CLIENT_ID"), env("PRIO_KEY_FORMAT")) {
                let id = Uuid::parse_str(id.trim())
                    .map_err(|_| anyhow!("PRIO_CLIENT_ID isn't a client id"))?;
                let f = f
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|n| KeyFormat::from_u8(*n).is_ok())
                    .ok_or_else(|| anyhow!("PRIO_KEY_FORMAT must be 1 or 2"))?;
                return Ok((id, f));
            }
            if matches!(&e, PrioError::Account { code, .. } if code == "missing_scope") {
                bail!("{e}: {NO_ACCOUNT_READ}");
            }
        } else if let Some(a) = files::read_account(dir) {
            return Ok((a.client_id, a.key_format));
        }
        Err(self.err(dir, e))
    }
}

/// This device's key: `PRIO_KEY`, else `encryption.key`.
fn local_key(dir: &Path) -> Result<EncryptionKey> {
    match env("PRIO_KEY") {
        Some(k) => Ok(parse_key(&k)?.key),
        None => files::read_encryption_key(dir)?.ok_or_else(|| {
            anyhow!("No encryption key on this device. Run `prio login`, or set PRIO_KEY.")
        }),
    }
}

/// `prio join [<code>]`: a pairing code (from `prio pair` or Settings →
/// Devices), or a legacy `prio://join` link, which signs in instead.
pub async fn join(
    engine: &Engine,
    dir: &Path,
    json: bool,
    code: Option<String>,
    device_name: Option<String>,
    mode: Option<JoinMode>,
) -> Result<()> {
    let text = match code {
        Some(c) if c != "-" => c,
        _ => prompt::secret("Pairing code: ")?,
    };
    let parsed = match PairCode::parse(&text) {
        Ok(p) => p,
        Err(_) if parse_key(&text).is_ok() => bail!(BARE_KEY),
        Err(e) => return Err(e.into()),
    };
    let mode = mode.map(LoginMode::Join);
    match parsed {
        PairCode::LegacyJoin { server, key } => {
            let server = match server {
                Some(s) => s,
                None => ServerUrl::parse(&key.url)?,
            };
            eprintln!(
                "This is an older link: sign in to {} instead.",
                host_of(&server)
            );
            let args = LoginArgs {
                server: Some(server.as_str().to_string()),
                email: None,
                key_stdin: false,
                device_name,
                mode,
                key: Some(key.encode()),
                paired: false,
            };
            login(engine, dir, json, args).await
        }
        PairCode::Pair { server, grant, key } => {
            let device = device_name.clone().unwrap_or_else(default_device_name);
            let api = api(&server)?;
            let signed = api.redeem(&grant, &device).await.map_err(redeem_error)?;
            let email = match api.me(&signed.session).await {
                Ok(me) => me.email,
                Err(e) => {
                    let _ = api.logout(&signed.session).await;
                    return Err(e.into());
                }
            };
            let args = LoginArgs {
                server: Some(server.as_str().to_string()),
                email: Some(email.clone()),
                key_stdin: false,
                device_name,
                mode,
                key: Some(key.to_raw()),
                paired: true,
            };
            complete(engine, dir, json, &args, &server, &email, signed, &api).await
        }
    }
}

fn redeem_error(e: PrioError) -> anyhow::Error {
    match e {
        PrioError::Account { code, .. } if code == "grant_invalid" => anyhow!(
            "This pairing code is used up or expired. Make a new one on the other device (`prio pair`, or Settings → Devices → Set up another device)."
        ),
        PrioError::Account { code, .. } if code.starts_with("http_") => {
            anyhow!("That address isn't a Prio server.")
        }
        PrioError::SyncUnreachable(_) => anyhow!("Couldn't reach that address."),
        e => e.into(),
    }
}

/// `prio pair`: a pairing code for another device, shown once.
pub async fn pair(dir: &Path, json: bool) -> Result<()> {
    let s = signed(dir)?;
    let key = local_key(dir)?;
    let grant = s.api.pair(&s.session).await.map_err(|e| s.err(dir, e))?;
    let code = PairCode::pair_link(&s.server, &grant.grant, &key);
    if json {
        return print_json(&serde_json::json!({
            "code": code,
            "expires_ms": grant.expires_ms,
        }));
    }
    eprintln!("{PAIR_WARNING}");
    eprintln!(
        "On the other device, run `prio join` and paste it, or paste it in Prio's sign-in screen."
    );
    println!("{code}");
    Ok(())
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

/// `prio account`: who this device is signed in as. Never the key.
pub async fn account(dir: &Path, json: bool) -> Result<()> {
    let s = signed(dir)?;
    let me = s.me(dir).await?;
    if json {
        return print_json(&serde_json::json!({
            "server": s.server.as_str(),
            "email": me.email,
            "email_verified": me.email_verified,
            "client_id": me.client_id,
            "key_format": me.key_format,
            "allow_taskwarrior": me.allow_taskwarrior,
        }));
    }
    println!("server: {}", s.server);
    println!("email: {}", me.email);
    println!("verified: {}", yes_no(me.email_verified));
    println!("client id: {}", me.client_id);
    println!("key format: {}", me.key_format);
    println!("Taskwarrior: {}", on_off(me.allow_taskwarrior));
    Ok(())
}

/// `prio account delete [--yes]`: deletes the account on the server. This
/// device keeps its tasks and its key; it is signed out.
pub async fn account_delete(dir: &Path, json: bool, yes: bool) -> Result<()> {
    let s = signed(dir)?;
    s.device_only()?;
    eprintln!("{EXPORT_FIRST}");
    let question = format!(
        "Delete your account on {}? Its tasks are deleted from the server; this device keeps its copy.",
        host_of(&s.server)
    );
    if !prompt::confirm(&question, yes)? {
        bail!("Nothing was deleted. To delete the account, confirm, or pass `--yes`.");
    }
    let password = prompt::secret("Password: ")?;
    s.api
        .delete_account(&s.session, &password)
        .await
        .map_err(|e| s.err(dir, e))?;
    let mut removed = Vec::new();
    for f in [files::SESSION_FILE, files::ACCOUNT_FILE] {
        if files::remove(dir, f)? {
            removed.push(f);
        }
    }
    if json {
        return print_json(&serde_json::json!({ "deleted": true, "removed": removed }));
    }
    println!(
        "Deleted your account on {}. This device keeps its tasks and its key; `prio logout --remove-data` removes them.",
        host_of(&s.server)
    );
    Ok(())
}

/// `prio password [--keep <id>…]`: signs out every other session but the
/// kept ones (decision 6: all ticked by default).
pub async fn password(dir: &Path, json: bool, keep: &[i64]) -> Result<()> {
    let s = signed(dir)?;
    s.device_only()?;
    let current = prompt::secret("Current password: ")?;
    let new = prompt::secret("New password: ")?;
    let again = prompt::secret("New password again: ")?;
    if new != again {
        bail!("The new passwords don't match. Password not changed.");
    }
    let email = match files::read_account(dir) {
        Some(a) => a.email,
        None => s.me(dir).await?.email,
    };
    let local = email.split('@').next().unwrap_or_default().to_string();
    let strength = prio_core::strength::check(&new, &[&email, &local]);
    if strength.score < 3 {
        match &strength.warning {
            Some(w) => eprintln!("This password is weak: {w}"),
            None => eprintln!("This password is weak: it is easy to guess."),
        }
        for tip in &strength.suggestions {
            eprintln!("- {tip}");
        }
        if !prompt::ask("Use it anyway?")? {
            bail!("Password not changed.");
        }
    }
    let sessions = s
        .api
        .sessions(&s.session)
        .await
        .map_err(|e| s.err(dir, e))?;
    let others: Vec<i64> = sessions
        .iter()
        .filter(|x| !x.current)
        .map(|x| x.id)
        .collect();
    if let Some(k) = keep.iter().find(|k| !others.contains(k)) {
        bail!("No other device or token has id {k} (see `prio devices`). Password not changed.");
    }
    let revoke: Vec<i64> = others.into_iter().filter(|id| !keep.contains(id)).collect();
    s.api
        .change_password(&s.session, &current, &new, &revoke)
        .await
        .map_err(|e| s.err(dir, e))?;
    if json {
        return print_json(&serde_json::json!({ "changed": true, "signed_out": revoke.len() }));
    }
    println!("Password changed.");
    println!("Signed out {} other devices and tokens.", revoke.len());
    Ok(())
}

/// A time in milliseconds since the epoch, for `prio devices`.
fn shown_time(ms: i64) -> String {
    use chrono::TimeZone;
    match Utc.timestamp_millis_opt(ms).single() {
        Some(t) if ms > 0 => t.format("%Y-%m-%d %H:%M UTC").to_string(),
        _ => "never".to_string(),
    }
}

/// `prio devices`: the account's devices and tokens; `*` is this one.
pub async fn devices(dir: &Path, json: bool) -> Result<()> {
    let s = signed(dir)?;
    let list = s
        .api
        .sessions(&s.session)
        .await
        .map_err(|e| s.err(dir, e))?;
    if json {
        let v: Vec<_> = list
            .iter()
            .map(|x| {
                serde_json::json!({
                    "id": x.id,
                    "kind": x.kind,
                    "name": x.name,
                    "scopes": x.scopes,
                    "created_ms": x.created_ms,
                    "last_used_ms": x.last_used_ms,
                    "expires_ms": x.expires_ms,
                    "current": x.current,
                })
            })
            .collect();
        return print_json(&v);
    }
    println!(
        "  {:<6} {:<7} {:<30} {:<28} {:<21} EXPIRES",
        "ID", "KIND", "NAME", "SCOPES", "LAST USED"
    );
    for x in &list {
        let scopes = if x.kind == "token" {
            x.scopes.join(",")
        } else {
            "-".to_string()
        };
        let expires = x.expires_ms.map_or_else(|| "never".to_string(), shown_time);
        println!(
            "{} {:<6} {:<7} {:<30} {:<28} {:<21} {expires}",
            if x.current { '*' } else { ' ' },
            x.id,
            x.kind,
            x.name,
            scopes,
            shown_time(x.last_used_ms),
        );
    }
    Ok(())
}

/// `prio devices revoke <id>`: signs that device or token out.
pub async fn devices_revoke(dir: &Path, json: bool, id: i64) -> Result<()> {
    let s = signed(dir)?;
    let own = s
        .api
        .sessions(&s.session)
        .await
        .ok()
        .and_then(|l| l.into_iter().find(|x| x.current))
        .is_some_and(|x| x.id == id);
    s.api
        .revoke(&s.session, id)
        .await
        .map_err(|e| s.err(dir, e))?;
    if own && !s.from_env {
        files::remove(dir, files::SESSION_FILE)?;
    }
    if json {
        return print_json(&serde_json::json!({ "revoked": id, "signed_out": own }));
    }
    if own {
        println!("Revoked {id}, this device's own session: signed out.");
    } else {
        println!("Revoked {id}.");
    }
    Ok(())
}

/// A token's name: 1 to 100 characters after trimming.
pub fn token_name(name: &str) -> Result<String> {
    let name = name.trim();
    let n = name.chars().count();
    if !(1..=100).contains(&n) {
        bail!("A token's name must be 1 to 100 characters.");
    }
    Ok(name.to_string())
}

/// A token's scopes: `sync` first and always, then the others asked for.
pub fn token_scopes(asked: &[String]) -> Result<Vec<String>> {
    let mut scopes = vec!["sync".to_string()];
    for s in asked {
        let s = s.trim();
        if !SCOPES.contains(&s) {
            bail!("unknown scope {s:?}: use {}", SCOPES.join(", "));
        }
        if !scopes.iter().any(|x| x == s) {
            scopes.push(s.to_string());
        }
    }
    Ok(scopes)
}

/// `--expires`: 30 or 90 (days), or a date (`YYYY-MM-DD`, from 00:00 UTC).
pub fn token_expiry(arg: Option<&str>, now: chrono::DateTime<Utc>) -> Result<TokenExpiry> {
    let Some(arg) = arg.map(str::trim) else {
        return Ok(TokenExpiry::Never);
    };
    match arg {
        "30" => return Ok(TokenExpiry::Days(30)),
        "90" => return Ok(TokenExpiry::Days(90)),
        _ => {}
    }
    let date = (arg.len() == 10)
        .then(|| chrono::NaiveDate::parse_from_str(arg, "%Y-%m-%d").ok())
        .flatten()
        .ok_or_else(|| anyhow!("--expires takes 30, 90 or a date (YYYY-MM-DD)."))?;
    let at = date.and_time(chrono::NaiveTime::MIN).and_utc();
    if at <= now {
        bail!("The expiry date must be in the future.");
    }
    Ok(TokenExpiry::At(at.timestamp_millis()))
}

/// `prio token create <name> [--scope <s>]… [--expires …]`: prints the
/// token once, then the settings an agent needs besides the key.
pub async fn token_create(
    dir: &Path,
    json: bool,
    name: &str,
    scopes: &[String],
    expires: Option<&str>,
) -> Result<()> {
    let s = signed(dir)?;
    let name = token_name(name)?;
    let scopes = token_scopes(scopes)?;
    let expiry = token_expiry(expires, Utc::now())?;
    if scopes.iter().any(|x| x == "pair") {
        eprintln!("{PAIR_SCOPE}");
    }
    let (client_id, format) = s.client(dir).await?;
    let t = s
        .api
        .create_token(&s.session, &name, &scopes, expiry)
        .await
        .map_err(|e| s.err(dir, e))?;
    if json {
        return print_json(&serde_json::json!({
            "id": t.id,
            "name": name,
            "scopes": scopes,
            "token": t.token.as_str(),
            "server": s.server.as_str(),
            "client_id": client_id,
            "key_format": format,
        }));
    }
    println!("{}", t.token.as_str());
    println!(
        "PRIO_SERVER={} PRIO_CLIENT_ID={client_id} PRIO_KEY_FORMAT={format}",
        s.server
    );
    eprintln!(
        "Token {} ({name}) is shown only this once: set it as PRIO_TOKEN. The agent also needs PRIO_KEY (`prio key show --yes-show-key`).",
        t.id
    );
    Ok(())
}

/// `prio token rm <id>`.
pub async fn token_rm(dir: &Path, json: bool, id: i64) -> Result<()> {
    let s = signed(dir)?;
    let list = s.api.sessions(&s.session).await.map_err(|e| {
        s.err(dir, e).context(format!(
            "couldn't check that {id} is a token (`prio devices revoke {id}` signs out any device or token)"
        ))
    })?;
    match list.iter().find(|x| x.id == id) {
        None => bail!("No token has id {id} (see `prio devices`)."),
        Some(x) if x.kind != "token" => {
            bail!("{id} is a device, not a token: use `prio devices revoke {id}`.")
        }
        Some(_) => {}
    }
    s.api
        .revoke(&s.session, id)
        .await
        .map_err(|e| s.err(dir, e))?;
    if json {
        return print_json(&serde_json::json!({ "removed": id }));
    }
    println!("Removed token {id}.");
    Ok(())
}

/// `prio key show --yes-show-key [--raw]`: the words, or the raw string.
pub fn key_show(dir: &Path, json: bool, yes_show_key: bool, raw: bool) -> Result<()> {
    if !yes_show_key {
        bail!(
            "`prio key show` prints your encryption key, which unlocks all your tasks: anyone who sees it can read them. To print it, run `prio key show --yes-show-key` (add `--raw` for the 43-character form)."
        );
    }
    let key = local_key(dir)?;
    let (name, shown) = if raw {
        ("raw", key.to_raw())
    } else {
        ("words", key.to_words())
    };
    if json {
        return print_json(&serde_json::json!({ name: shown }));
    }
    println!("{shown}");
    Ok(())
}

/// `prio taskwarrior on|off`: on shows Taskwarrior's three settings, but
/// never the key itself.
pub async fn taskwarrior(dir: &Path, json: bool, on: bool) -> Result<()> {
    let s = signed(dir)?;
    // Read before anything changes: a token may lack account:read.
    let client = if on { Some(s.client(dir).await?) } else { None };
    let now = s
        .api
        .set_taskwarrior(&s.session, on)
        .await
        .map_err(|e| s.err(dir, e))?;
    if !now {
        if json {
            return print_json(&serde_json::json!({ "allow_taskwarrior": false }));
        }
        println!("Allow Taskwarrior is off: no Taskwarrior can sync with this account.");
        return Ok(());
    }
    let (client_id, format) = match client {
        Some(c) => c,
        None => s.client(dir).await?,
    };
    if json {
        return print_json(&serde_json::json!({
            "allow_taskwarrior": true,
            "server": s.server.as_str(),
            "client_id": client_id,
            "key_format": format,
        }));
    }
    println!("Allow Taskwarrior is on. Taskwarrior's settings:");
    println!("sync.server.url={}", s.server);
    println!("sync.server.client_id={client_id}");
    if format == KeyFormat::Raw as u8 {
        println!("sync.encryption_secret: run `prio key show --raw --yes-show-key`");
    } else {
        println!(
            "This account's key can't be typed into Taskwarrior: run `prio key rotate` first."
        );
    }
    Ok(())
}

/// `prio key rotate --abort`: drops a pending rotation (this device's or
/// another's). Nothing pending is fine too. A pending key this device kept
/// is settled after the abort: the abort runs after any commit still in
/// flight, so the account's client id is final then.
pub async fn key_rotate_abort(engine: &Engine, dir: &Path, json: bool) -> Result<()> {
    let s = signed(dir)?;
    s.device_only()?;
    let password = prompt::secret("Password: ")?;
    s.api
        .rotate_abort(&s.session, &password)
        .await
        .map_err(|e| s.err(dir, e))?;
    match settle_pending_key(dir, &s.server, &s.session, Some(&password)).await? {
        Settled::Adopted {
            client_id,
            format,
            key,
        } => {
            let applied = finish_adopted(engine, &s, client_id, format, &key).await?;
            return report_adopted(json, applied);
        }
        Settled::Unknown(e) => bail!("{ROTATION_UNKNOWN} Try again when the server answers ({e})."),
        Settled::NeedsAbort => bail!("{ROTATION_UNKNOWN} Run `prio key rotate --abort` again."),
        Settled::Damaged(why) => {
            // The abort above went through. The file may hold the only copy
            // of a key: move it aside, never delete it.
            let name = files::set_pending_key_aside(dir)?;
            // The abort runs after any commit still in flight, so `me` is
            // final: a different client id means the rotation went through.
            let went_through = match (s.api.me(&s.session).await, files::read_account(dir)) {
                (Ok(me), Some(a)) => me.client_id != a.client_id,
                _ => false,
            };
            if json {
                return print_json(
                    &serde_json::json!({ "aborted": true, "set_aside": name, "rotated": went_through }),
                );
            }
            println!(
                "{why}. It is set aside as {name}; delete it once you're sure it isn't needed."
            );
            if went_through {
                println!(
                    "The key rotation went through: the account has a new key, and this device's copy of it is in {name}. Run `prio login` with the new key."
                );
            } else {
                println!("No key rotation is pending now: the old key stays in use.");
            }
            return Ok(());
        }
        Settled::Nothing | Settled::Dropped => {}
    }
    if json {
        return print_json(&serde_json::json!({ "aborted": true }));
    }
    println!("No key rotation is pending now: the old key stays in use.");
    Ok(())
}

impl Signed {
    /// The error for a rotation that failed before its commit was sent:
    /// drops it (best effort), so the old key keeps working everywhere.
    async fn not_replaced(&self, password: &str, e: anyhow::Error) -> anyhow::Error {
        let aborted = self.api.rotate_abort(&self.session, password).await.is_ok();
        let next = if aborted {
            "Run `prio key rotate` to try again."
        } else {
            "Run `prio key rotate` again or `prio key rotate --abort`."
        };
        anyhow!("{e:#}. The key wasn't replaced: this device keeps the old key. {next}")
    }
}

/// Makes `key` (the account's new client id and format) this device's key:
/// `encryption.key`, `account.json` and `last_client_id`, then drops the
/// pending key. The replica still needs a rejoin onto the new history.
fn adopt_key(
    dir: &Path,
    server: &ServerUrl,
    email: &str,
    client_id: Uuid,
    format: KeyFormat,
    key: &EncryptionKey,
) -> Result<()> {
    files::write_encryption_key(dir, key)?;
    let mut account = files::read_account(dir).unwrap_or_else(|| AccountFile {
        server: server.as_str().to_string(),
        email: email.to_string(),
        client_id,
        key_format: format as u8,
    });
    account.client_id = client_id;
    account.key_format = format as u8;
    files::write_account(dir, &account)?;
    write_last_client(dir, client_id);
    files::remove(dir, files::PENDING_KEY_FILE)?;
    Ok(())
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

/// What became of a rotation whose outcome this device didn't learn.
pub enum Settled {
    /// No pending key.
    Nothing,
    /// The commit went through: the new key is this device's now, and the
    /// replica must rejoin.
    Adopted {
        client_id: Uuid,
        format: KeyFormat,
        key: EncryptionKey,
    },
    /// It didn't: the pending key was dropped.
    Dropped,
    /// The account still has the old id, but only an abort (it needs the
    /// password) makes that final; the pending key stays.
    NeedsAbort,
    /// Still unknown (the server didn't answer); the pending key stays.
    Unknown(PrioError),
    /// The pending key file is damaged: it stays where it is, untouched.
    Damaged(String),
}

/// Settles a pending key left by `prio key rotate` (`encryption.key.pending`).
/// With `password`, aborts first (see [`pending_outcome`]), then asks `me`.
pub async fn settle_pending_key(
    dir: &Path,
    server: &ServerUrl,
    session: &Session,
    password: Option<&str>,
) -> Result<Settled> {
    let p = match files::read_pending_key(dir) {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(Settled::Nothing),
        Err(e) if files::is_damaged_pending_key(&e) => return Ok(Settled::Damaged(e.to_string())),
        Err(e) => return Err(e),
    };
    let api = api(server)?;
    let aborted = match password {
        None => false,
        Some(pw) => match api.rotate_abort(session, pw).await {
            Ok(()) => true,
            Err(e @ PrioError::Account { .. }) if matches!(&e, PrioError::Account { code, .. } if code == "wrong_password") =>
            {
                return Err(e.into());
            }
            Err(_) => false,
        },
    };
    let me = api.me(session).await;
    let now = me.as_ref().ok().map(|m| m.client_id);
    match (
        pending_outcome(p.client_id, p.old_client_id, aborted, now),
        me,
    ) {
        (PendingOutcome::Adopt, Ok(m)) => {
            let format = KeyFormat::from_u8(m.key_format)?;
            adopt_key(dir, server, &m.email, p.client_id, format, &p.key)?;
            Ok(Settled::Adopted {
                client_id: p.client_id,
                format,
                key: p.key,
            })
        }
        (PendingOutcome::Drop, _) => {
            files::remove(dir, files::PENDING_KEY_FILE)?;
            Ok(Settled::Dropped)
        }
        (_, Err(e)) => Ok(Settled::Unknown(e)),
        (_, Ok(_)) => Ok(Settled::NeedsAbort),
    }
}

/// Settles a pending key before a sync: whether the replica must rejoin.
/// A rotation that may still be pending blocks the account's writes; on a
/// terminal it is dropped (after the password), else the way to drop it is
/// printed.
pub async fn settle_for_sync(dir: &Path, server: &ServerUrl, session: &Session) -> Result<bool> {
    let mut settled = settle_pending_key(dir, server, session, None).await?;
    if matches!(settled, Settled::NeedsAbort) {
        if prompt::stdin_is_terminal() {
            eprintln!(
                "Your last `prio key rotate` didn't finish, and it blocks this account's changes from syncing: dropping it."
            );
            let password = prompt::secret("Password: ")?;
            settled = settle_pending_key(dir, server, session, Some(&password)).await?;
        } else {
            eprintln!("warning: {ROTATION_NEEDS_ABORT}");
            return Ok(false);
        }
    }
    Ok(match settled {
        Settled::Adopted { .. } => {
            eprintln!("{ROTATION_FINISHED}");
            true
        }
        Settled::Dropped => {
            eprintln!("Your last `prio key rotate` didn't go through: this device keeps its key.");
            false
        }
        Settled::NeedsAbort => {
            eprintln!("warning: {ROTATION_NEEDS_ABORT}");
            false
        }
        Settled::Unknown(e) => {
            eprintln!("warning: {ROTATION_UNKNOWN} ({e})");
            false
        }
        Settled::Damaged(why) => {
            eprintln!("warning: {why}. Syncing with the saved key. {DAMAGED_PENDING_HELP}");
            false
        }
        Settled::Nothing => false,
    })
}

const DAMAGED_PENDING_HELP: &str = "Run `prio key rotate --abort` to drop the rotation and set the file aside as encryption.key.pending.damaged.";

const ROTATION_FINISHED: &str =
    "Your last `prio key rotate` went through: this device now uses the new key.";
const ROTATION_UNKNOWN: &str = "Your last `prio key rotate` hasn't settled yet (the server didn't say whether it went through); its new key is kept on this device until it does.";
const ROTATION_NEEDS_ABORT: &str = "Your last `prio key rotate` didn't finish. Run `prio key rotate --abort` (it asks for your password) to drop it: until then this device's changes can't sync.";

/// The replica's rejoin onto the history of a key adopted from a pending
/// rotation: the number of this device's changes added.
async fn finish_adopted(
    engine: &Engine,
    s: &Signed,
    client_id: Uuid,
    format: KeyFormat,
    key: &EncryptionKey,
) -> Result<usize> {
    let cfg = SyncConfig::session(&s.server, &s.session, client_id, key, format, false);
    let moved = engine.rejoin(cfg).await.map_err(|e| {
        anyhow!("{ROTATION_FINISHED} It couldn't sync yet: {e}. Run `prio sync --rejoin`.")
    })?;
    Ok(moved.applied)
}

fn report_adopted(json: bool, applied: usize) -> Result<()> {
    if json {
        return print_json(&serde_json::json!({
            "finished_earlier_rotation": true,
            "applied": applied,
        }));
    }
    if applied > 0 {
        println!("{}", changes_added(applied));
    }
    println!("{ROTATION_FINISHED}");
    Ok(())
}

/// `prio key rotate [--yes]` (the spec's "Key rotation"):
/// 1. syncs this device under the old key;
/// 2. reads the account's tasks into a bare copy in memory (a pull: it
///    never writes to the old history);
/// 3. `rotate/begin`, which write-blocks the old history; pulls again into
///    the copy (what other devices wrote before the block), then uploads
///    the copy under a new key to the pending client id;
/// 4. saves the new key as `encryption.key.pending`, shows its words, then
///    `rotate/commit`;
/// 5. makes the new key this device's and moves this replica to the new
///    history (a rejoin: nothing of this device's is lost).
///
/// This device's own replica isn't touched before the commit, so any
/// failure before it leaves the old key and the session working; the
/// pending rotation is dropped (`rotate/abort`). A failed commit may still
/// be running on the server, so it is aborted first and `me` asked after
/// ([`pending_outcome`]); if the outcome stays unknown the pending key
/// stays, and the next `prio sync`, `prio key rotate` or `prio key rotate
/// --abort` settles it ([`settle_pending_key`]).
pub async fn key_rotate(engine: &Engine, dir: &Path, json: bool, yes: bool) -> Result<()> {
    if env("PRIO_KEY").is_some() {
        bail!("Unset PRIO_KEY first: after the rotation it would override the new key.");
    }
    let s = signed(dir)?;
    s.device_only()?;
    let mut password = None;
    let mut settled = settle_pending_key(dir, &s.server, &s.session, None).await?;
    if matches!(settled, Settled::NeedsAbort) {
        eprintln!(
            "Your last `prio key rotate` didn't finish: dropping it first (the server waits for that)."
        );
        let pw = prompt::secret("Password: ")?;
        settled = settle_pending_key(dir, &s.server, &s.session, Some(&pw)).await?;
        password = Some(pw);
    }
    match settled {
        Settled::Nothing | Settled::Dropped => {}
        Settled::Adopted {
            client_id,
            format,
            key,
        } => {
            let applied = finish_adopted(engine, &s, client_id, format, &key).await?;
            report_adopted(json, applied)?;
            if !json {
                println!(
                    "Nothing else changed: run `prio key rotate` again to replace it once more."
                );
            }
            return Ok(());
        }
        Settled::NeedsAbort => bail!("{ROTATION_UNKNOWN} Run `prio key rotate --abort`."),
        Settled::Unknown(e) => bail!("{ROTATION_UNKNOWN} Try again when the server answers ({e})."),
        Settled::Damaged(why) => bail!("{why}. {DAMAGED_PENDING_HELP}"),
    }
    let me = s.me(dir).await?;
    if files::read_account(dir).is_some_and(|a| a.client_id != me.client_id) {
        bail!(
            "This account's encryption key was replaced on another device. Run `prio login` with the new key."
        );
    }
    let old_format = KeyFormat::from_u8(me.key_format)?;
    let old_key = local_key(dir)?;
    eprintln!("{ROTATE_EXPLAIN}");
    if !prompt::confirm("Replace the encryption key?", yes)? {
        bail!("Nothing changed. To replace the key, confirm, or pass `--yes`.");
    }
    let password = match password {
        Some(p) => p,
        None => prompt::secret("Password: ")?,
    };
    let old = |avoid_snapshots| {
        SyncConfig::session(
            &s.server,
            &s.session,
            me.client_id,
            &old_key,
            old_format,
            avoid_snapshots,
        )
    };
    let first = |e: PrioError| s.err(dir, e).context("couldn't sync this device first");
    match engine.sync(old(false)).await {
        Ok(_) => {}
        // A rotation left pending (begun here or elsewhere) blocks writes; a
        // new one would replace it anyway.
        Err(PrioError::RotationInProgress) => {
            eprintln!(
                "Another key replacement was pending (started on this device or another, and never finished): dropping it first."
            );
            s.api
                .rotate_abort(&s.session, &password)
                .await
                .map_err(|e| s.err(dir, e))?;
            engine.sync(old(false)).await.map_err(first)?;
        }
        Err(e) => return Err(first(e)),
    }
    // A bare copy only pulls. Once before the begin, so that a snapshot the
    // server asks for (a write) can still go in; once after it, to catch
    // what other devices wrote until the block, with snapshots avoided.
    let read = |e: PrioError| s.err(dir, e).context("couldn't read this account's tasks");
    let copy = Engine::open_in_memory_bare(prio_core::engine::EngineConfig::local()).await?;
    copy.sync(old(false)).await.map_err(read)?;
    let pending = s
        .api
        .rotate_begin(&s.session, &password)
        .await
        .map_err(|e| s.err(dir, e))?;
    if let Err(e) = copy.sync(old(true)).await {
        return Err(s.not_replaced(&password, read(e)).await);
    }
    let new_key = EncryptionKey::generate();
    let up = SyncConfig::session(
        &s.server,
        &s.session,
        pending,
        &new_key,
        KeyFormat::Raw,
        false,
    );
    if let Err(e) = copy.upload_to_server(up).await {
        return Err(s.not_replaced(&password, e.into()).await);
    }
    drop(copy);
    // Kept on disk from before the commit until its outcome is known: the
    // server's tasks are under this key once it goes through.
    let saved = files::write_pending_key(
        dir,
        &files::PendingKey {
            client_id: pending,
            old_client_id: me.client_id,
            key: new_key.clone(),
        },
    );
    if let Err(e) = saved {
        let _ = files::remove(dir, files::PENDING_KEY_FILE);
        return Err(s.not_replaced(&password, e).await);
    }
    let words = new_key.to_words();
    // Shown before the commit (on stderr with --json, which keeps stdout
    // for the JSON).
    if json {
        eprintln!("{SAVE_THESE}\n\n{words}\n");
    } else {
        println!("{SAVE_THESE}");
        println!();
        println!("{words}");
        println!();
    }
    let format = match s.api.rotate_commit(&s.session, &password).await {
        Ok((id, f)) if id == pending => f,
        Ok(_) => bail!(
            "The server moved the account to a client id this device didn't upload to. {ROTATION_UNKNOWN}"
        ),
        // The commit may have gone through (a lost reply) or still be
        // running on the server (a timeout): abort first, which the server
        // runs after it, then ask `me`.
        Err(e) => {
            let aborted = s.api.rotate_abort(&s.session, &password).await.is_ok();
            let now = s.api.me(&s.session).await;
            let id = now.as_ref().ok().map(|m| m.client_id);
            match (pending_outcome(pending, me.client_id, aborted, id), now) {
                (PendingOutcome::Adopt, Ok(m)) => KeyFormat::from_u8(m.key_format)?,
                (PendingOutcome::Drop, _) => {
                    files::remove(dir, files::PENDING_KEY_FILE)?;
                    bail!(
                        "{e}. The key wasn't replaced: this device keeps the old key (the new words shown above aren't used). Run `prio key rotate` to try again."
                    );
                }
                _ => bail!(
                    "Couldn't tell whether the key was replaced ({e}). {ROTATION_UNKNOWN} Run `prio sync` to finish it."
                ),
            }
        }
    };
    adopt_key(dir, &s.server, &me.email, pending, format, &new_key)?;
    let cfg = SyncConfig::session(&s.server, &s.session, pending, &new_key, format, false);
    let moved = engine.rejoin(cfg).await.map_err(|e| {
        anyhow!(
            "The key was replaced, but this device couldn't switch to it yet: {e}. Run `prio sync --rejoin`."
        )
    })?;
    if json {
        return print_json(&serde_json::json!({
            "client_id": pending,
            "key_format": format as u8,
            "words": words,
            "applied": moved.applied,
        }));
    }
    if moved.applied > 0 {
        println!("{}", changes_added(moved.applied));
    }
    println!(
        "Replaced the encryption key. Your other devices are signed out: sign in on each with the new words."
    );
    if me.allow_taskwarrior {
        println!(
            "Allow Taskwarrior was turned off: `prio taskwarrior on` turns it on with the new settings."
        );
    }
    Ok(())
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

    /// `rejected_why` against a canned account API: `me` (unverified, the
    /// same client id), `info` and `sessions` (the caller's scopes).
    fn rejected_with(email_confirmation: bool, scopes: &str) -> String {
        let id = Uuid::new_v4();
        let scopes = scopes.to_string();
        let url = prio_core::test_support::http_server(move |path| {
            let body = if path.ends_with("/me") {
                format!(
                    r#"{{"email":"e@example.test","email_verified":false,"client_id":"{id}","key_format":2,"allow_taskwarrior":false}}"#
                )
            } else if path.ends_with("/info") {
                format!(
                    r#"{{"signup":"open","smtp":false,"email_confirmation":{email_confirmation},"version":"t"}}"#
                )
            } else {
                format!(
                    r#"[{{"id":1,"kind":"token","name":"agent","scopes":{scopes},"created_ms":0,"last_used_ms":0,"expires_ms":null,"current":true}}]"#
                )
            };
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
        });
        let server = ServerUrl::parse(&url).unwrap();
        let session = Session::new("a".repeat(43)).unwrap();
        let e = PrioError::SyncRejected("the server answered 403".into());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(rejected_why(&server, &session, id, e))
            .to_string()
    }

    #[test]
    fn unverified_means_unconfirmed_only_where_confirmation_is_required() {
        const CONFIRM: &str =
            "Confirm your email to start syncing. Your tasks are safe on this device.";
        // No email on the server: every account is unverified.
        let no_sync = rejected_with(false, r#"["account:read"]"#);
        assert!(no_sync.contains("sync scope"), "{no_sync}");
        assert!(!no_sync.contains(CONFIRM));
        let other = rejected_with(false, r#"["sync","account:read"]"#);
        assert_eq!(other, "sync rejected: the server answered 403");
        assert_eq!(rejected_with(true, r#"["sync","account:read"]"#), CONFIRM);
    }

    #[test]
    fn join_question_always_offers_rejoin() {
        for recommend in [false, true] {
            let q = join_question(recommend);
            assert!(
                q.contains("--rejoin (same tasks under a new key: keeps this device's changes)"),
                "{q}"
            );
            assert!(
                q.contains("--merge") && q.contains("--keep-local") && q.contains("--keep-server")
            );
            assert_eq!(q.contains("(recommended)"), recommend, "{q}");
        }
    }

    #[test]
    fn token_names_scopes_and_expiry() {
        assert_eq!(token_name("  agent ").unwrap(), "agent");
        assert!(token_name(&"é".repeat(100)).is_ok());
        for bad in ["", "   ", &"x".repeat(101)] {
            assert!(token_name(bad).is_err(), "{bad:?}");
        }
        let s = |v: &[&str]| token_scopes(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&[]).unwrap(), ["sync"]);
        assert_eq!(s(&["pair", "sync", "pair"]).unwrap(), ["sync", "pair"]);
        assert!(
            s(&["admin"])
                .unwrap_err()
                .to_string()
                .contains("unknown scope")
        );
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-11T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(token_expiry(None, now).unwrap(), TokenExpiry::Never);
        assert_eq!(
            token_expiry(Some("30"), now).unwrap(),
            TokenExpiry::Days(30)
        );
        assert_eq!(
            token_expiry(Some(" 90 "), now).unwrap(),
            TokenExpiry::Days(90)
        );
        let at = chrono::DateTime::parse_from_rfc3339("2027-01-31T00:00:00Z").unwrap();
        assert_eq!(
            token_expiry(Some("2027-01-31"), now).unwrap(),
            TokenExpiry::At(at.timestamp_millis())
        );
        for bad in ["45", "2027-1-31", "tomorrow", "2026-12-11"] {
            assert!(token_expiry(Some(bad), now).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_paired_join_question_asks_for_a_new_code() {
        for recommend in [false, true] {
            let q = join_question_paired(recommend);
            assert!(
                q.contains("make a new pairing code (this one is used up)")
                    || q.contains("Make a new pairing code (this one is used up)"),
                "{q}"
            );
            assert!(q.contains("--rejoin (same tasks under a new key"), "{q}");
            assert_eq!(q.contains("(recommended)"), recommend, "{q}");
        }
        // The login wording is unchanged.
        assert!(join_question(false).contains(": rerun `prio login` with --rejoin"));
        assert!(join_question(true).contains(". Rerun `prio login` with --rejoin"));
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

    #[test]
    fn device_name_is_at_most_100_characters() {
        let name = default_device_name();
        assert!(name.starts_with("prio CLI on "), "{name}");
        assert!(name.chars().count() <= 100);
    }
}
