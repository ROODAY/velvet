//! The operator CLI, `prio-server admin <command>`: works on the databases
//! in `DATA_DIR` directly, so no running server is needed, and it is safe
//! next to one (both databases are SQLite in WAL mode; writes wait for each
//! other through SQLite's locking and busy timeout).
//!
//! - `create-user <email> [--client-id <uuid>] [--allow-taskwarrior]`: an
//!   account with no password, and a set-password link for its owner (a
//!   reset link, which also confirms the address). `--client-id` attaches
//!   existing sync data (the account is `key_format = 1`) and marks the
//!   address confirmed, so the builds already syncing that id keep syncing
//!   while email confirmation is on.
//! - `invite [--expires <days>]`: an invite link (`SIGNUP=invite`), or the
//!   signup link (`SIGNUP=open`).
//! - `reset-link <email>`: a password reset link to pass on.
//! - `disable <email>`, `enable <email>`.
//! - `delete <email> --yes`: purges the account's sync data, then deletes it.
//! - `list`: every account.
//! - `orphans`: client ids in the sync database no account owns. Deletes
//!   nothing.

use std::fmt::Display;
use std::io::Write;

use chrono::{TimeZone, Utc};
use uuid::Uuid;

use crate::accounts::api::{KEY_FORMAT, new_client_id};
use crate::accounts::db::{Account, DbError, EmailPurpose};
use crate::accounts::rotation::purge_and_delete;
use crate::accounts::secret::{dummy_hash, normalize_email};
use crate::{AppState, Config, PrioServer, SignupMode, mail, ms, now_ms};

const USAGE: &str = "usage: prio-server admin <command>
  create-user <email> [--client-id <uuid>] [--allow-taskwarrior]
  invite [--expires <days>]
  reset-link <email>
  disable <email>
  enable <email>
  delete <email> --yes
  list
  orphans";

/// The key format of an account created on existing sync data.
const LEGACY_KEY_FORMAT: u8 = 1;

/// Runs one command (`args` are the words after `admin`) on the databases in
/// `cfg.data_dir`, writing its output to `out`. The error is the message
/// for the operator. Drives its own runtime: call it outside one (or from a
/// blocking thread).
pub fn run(args: &[String], cfg: &Config, out: &mut impl Write) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("starting the runtime failed: {e}"))?;
    runtime.block_on(command(args, cfg, out))
}

async fn command(args: &[String], cfg: &Config, out: &mut impl Write) -> Result<(), String> {
    let Some((name, rest)) = args.split_first() else {
        return Err(USAGE.into());
    };
    let service = PrioServer::new(cfg.clone())?;
    let state = &*service.state;
    match name.as_str() {
        "create-user" => {
            let a = Parsed::new(rest, &["--client-id"], &["--allow-taskwarrior"])?;
            let email = a.one_positional()?;
            create_user(
                state,
                out,
                email,
                a.value("--client-id"),
                a.has("--allow-taskwarrior"),
            )
            .await
        }
        "invite" => {
            let a = Parsed::new(rest, &["--expires"], &[])?;
            a.no_positional()?;
            invite(state, out, a.value("--expires")).await
        }
        "reset-link" => {
            let a = Parsed::new(rest, &[], &[])?;
            reset_link(state, out, a.one_positional()?).await
        }
        "disable" | "enable" => {
            let a = Parsed::new(rest, &[], &[])?;
            let account = find(state, a.one_positional()?).await?;
            let disable = name == "disable";
            state
                .db
                .set_disabled(account.id, disable)
                .await
                .map_err(failed)?;
            let done = if disable { "Disabled" } else { "Enabled" };
            say(out, format!("{done} {}.", account.email))
        }
        "delete" => {
            let a = Parsed::new(rest, &[], &["--yes"])?;
            delete(state, out, a.one_positional()?, a.has("--yes")).await
        }
        "list" => {
            Parsed::new(rest, &[], &[])?.no_positional()?;
            list(state, out).await
        }
        "orphans" => {
            Parsed::new(rest, &[], &[])?.no_positional()?;
            orphans(state, out).await
        }
        _ => Err(USAGE.into()),
    }
}

async fn create_user(
    state: &AppState,
    out: &mut impl Write,
    email: &str,
    client_id: Option<&str>,
    allow_taskwarrior: bool,
) -> Result<(), String> {
    let email = normalize_email(email).map_err(|_| format!("{email} isn't an email address."))?;
    let existing = client_id.is_some();
    let (client_id, key_format) = match client_id {
        None => (new_client_id(), KEY_FORMAT),
        Some(id) => (free_client_id(state, id).await?, LEGACY_KEY_FORMAT),
    };
    let now = now_ms();
    // No password matches the dummy hash: the owner sets one with the link.
    let account = match state
        .db
        .create_account(
            &email,
            &dummy_hash(&state.cfg.limits),
            client_id,
            key_format,
            now,
        )
        .await
    {
        Ok(account) => account,
        Err(DbError::EmailTaken) => return Err(format!("An account with {email} already exists.")),
        Err(e) => return Err(failed(e)),
    };
    if allow_taskwarrior {
        state
            .db
            .set_allow_taskwarrior(account.id, true)
            .await
            .map_err(failed)?;
    }
    // The operator vouches for the address of an account on existing data.
    if existing {
        state
            .db
            .set_verified(account.id, true)
            .await
            .map_err(failed)?;
    }
    let lifetime = state.cfg.limits.set_password_link;
    let link = reset_token(state, &account, lifetime).await?;
    say(
        out,
        format!(
            "Created {}. Set-password link (valid {}): {link}",
            account.email,
            days(lifetime)
        ),
    )
}

/// `id`, if no account owns it, as its client id or as a pending rotation's.
async fn free_client_id(state: &AppState, id: &str) -> Result<Uuid, String> {
    let client = Uuid::parse_str(id.trim())
        .ok()
        .filter(|c| !c.is_nil())
        .ok_or_else(|| format!("{id} isn't a client id (a UUID)."))?;
    if let Some(owner) = state
        .db
        .account_by_client_id(client)
        .await
        .map_err(failed)?
    {
        return Err(format!("Client id {client} belongs to {}.", owner.email));
    }
    if let Some(rotation) = state.db.rotation_by_pending(client).await.map_err(failed)? {
        let owner = state
            .db
            .account_by_id(rotation.account_id)
            .await
            .map_err(failed)?
            .map_or_else(|| "another account".to_string(), |a| a.email);
        return Err(format!(
            "Client id {client} is the new id of a key replacement in progress for {owner}."
        ));
    }
    Ok(client)
}

async fn invite(
    state: &AppState,
    out: &mut impl Write,
    expires: Option<&str>,
) -> Result<(), String> {
    let web = &state.cfg.web_url;
    match state.cfg.signup {
        SignupMode::Closed => {
            Err("Signup is closed. Set SIGNUP=invite or SIGNUP=open, or use create-user.".into())
        }
        SignupMode::Open => say(out, format!("Signup is open: {web}/#/signup")),
        SignupMode::Invite => {
            let lifetime = match expires {
                None => state.cfg.limits.invite,
                Some(v) => v
                    .trim()
                    .trim_end_matches('d')
                    .parse::<u64>()
                    .ok()
                    .filter(|&n| n > 0)
                    .map(|n| std::time::Duration::from_secs(n * 24 * 60 * 60))
                    .ok_or_else(|| format!("--expires {v}: give a number of days, such as 7."))?,
            };
            let now = now_ms();
            let (_, code) = state
                .db
                .create_invite(None, now + ms(lifetime), now)
                .await
                .map_err(failed)?;
            say(
                out,
                format!(
                    "Invite link (valid {}): {}",
                    days(lifetime),
                    mail::invite_link(web, &code)
                ),
            )
        }
    }
}

async fn reset_link(state: &AppState, out: &mut impl Write, email: &str) -> Result<(), String> {
    let account = find(state, email).await?;
    let lifetime = state.cfg.limits.admin_reset_link;
    let link = reset_token(state, &account, lifetime).await?;
    say(
        out,
        format!(
            "Reset link for {} (valid {}): {link}",
            account.email,
            count(lifetime.as_secs() / (60 * 60), "hour")
        ),
    )
}

async fn delete(
    state: &AppState,
    out: &mut impl Write,
    email: &str,
    yes: bool,
) -> Result<(), String> {
    let account = find(state, email).await?;
    if !yes {
        return Err(format!(
            "delete removes {} and all its tasks for good. Run it again with --yes to go ahead.",
            account.email
        ));
    }
    // The running server's `sync_writes` lock is in its own process and
    // doesn't order this against its writes; SQLite's locking does. Each
    // purge is one `BEGIN IMMEDIATE` transaction, which waits (busy timeout)
    // for a write in progress to commit, so no write lands half-purged. A
    // write the server lets through between the purges and the account's
    // deletion can still leave rows under the old id: `orphans` lists them.
    let _writes = state.sync_writes.write().await;
    // Read again under the lock, as the API's delete does.
    let account = find(state, &account.email).await?;
    purge_and_delete(state, &account).await.map_err(|_| {
        format!(
            "Deleting {} failed (see the error above); run it again.",
            account.email
        )
    })?;
    say(out, format!("Deleted {} and its tasks.", account.email))
}

async fn list(state: &AppState, out: &mut impl Write) -> Result<(), String> {
    let summaries = state.db.account_summaries().await.map_err(failed)?;
    let yes_no = |b: bool| if b { "yes" } else { "no" }.to_string();
    let mut rows = vec![
        [
            "EMAIL",
            "VERIFIED",
            "CLIENT ID",
            "SESSIONS",
            "TASKWARRIOR",
            "LAST SYNC",
        ]
        .map(String::from),
    ];
    for s in summaries {
        let last = s
            .last_used_ms
            .and_then(|t| Utc.timestamp_millis_opt(t).single())
            .map_or_else(
                || "-".to_string(),
                |t| t.format("%Y-%m-%d %H:%M UTC").to_string(),
            );
        rows.push([
            s.account.email,
            yes_no(s.account.email_verified),
            s.account.client_id.to_string(),
            s.sessions.to_string(),
            yes_no(s.account.allow_taskwarrior),
            last,
        ]);
    }
    let mut widths = [0; 6];
    for row in &rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    for row in &rows {
        let line: Vec<String> = row
            .iter()
            .zip(widths)
            .map(|(cell, w)| format!("{cell:<w$}"))
            .collect();
        say(out, line.join("  ").trim_end().to_string())?;
    }
    Ok(())
}

async fn orphans(state: &AppState, out: &mut impl Write) -> Result<(), String> {
    let storage = state.sync_storage.clone();
    let clients = tokio::task::spawn_blocking(move || storage.client_ids())
        .await
        .map_err(failed)?
        .map_err(|e| format!("reading the sync database failed: {e:#}"))?;
    let known = state.db.known_client_ids().await.map_err(failed)?;
    let orphans: Vec<Uuid> = clients.into_iter().filter(|c| !known.contains(c)).collect();
    for id in &orphans {
        say(out, id.to_string())?;
    }
    say(
        out,
        format!(
            "{} orphaned client id{}",
            orphans.len(),
            plural(orphans.len() as u64)
        ),
    )
}

/// The account with `email`, or an error naming it.
async fn find(state: &AppState, email: &str) -> Result<Account, String> {
    state
        .db
        .account_by_email(email)
        .await
        .map_err(failed)?
        .ok_or_else(|| {
            let shown = normalize_email(email).unwrap_or_else(|_| email.trim().to_string());
            format!("No account with {shown}.")
        })
}

/// A new reset link for `account`, valid for `lifetime`.
async fn reset_token(
    state: &AppState,
    account: &Account,
    lifetime: std::time::Duration,
) -> Result<String, String> {
    let now = now_ms();
    let (_, token) = state
        .db
        .create_email_token(account.id, EmailPurpose::Reset, now + ms(lifetime), now)
        .await
        .map_err(failed)?;
    Ok(mail::reset_link(&state.cfg.web_url, &token))
}

fn days(d: std::time::Duration) -> String {
    count(d.as_secs() / (24 * 60 * 60), "day")
}

/// `7 days`, `1 day`.
fn count(n: u64, unit: &str) -> String {
    format!("{n} {unit}{}", plural(n))
}

fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn failed(e: impl Display) -> String {
    format!("the database failed: {e}")
}

fn say(out: &mut impl Write, line: String) -> Result<(), String> {
    writeln!(out, "{line}").map_err(|e| format!("writing the output failed: {e}"))
}

/// A command's arguments: positionals, flags with a value (`valued`) and
/// flags without (`switches`). Anything else is an error.
struct Parsed<'a> {
    positional: Vec<&'a str>,
    values: Vec<(&'a str, &'a str)>,
    switches: Vec<&'a str>,
}

impl<'a> Parsed<'a> {
    fn new(args: &'a [String], valued: &[&str], switches: &[&str]) -> Result<Parsed<'a>, String> {
        let mut parsed = Parsed {
            positional: Vec::new(),
            values: Vec::new(),
            switches: Vec::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let arg = arg.as_str();
            if valued.contains(&arg) {
                let value = args.next().ok_or_else(|| format!("{arg} needs a value."))?;
                parsed.values.push((arg, value.as_str()));
            } else if switches.contains(&arg) {
                parsed.switches.push(arg);
            } else if arg.starts_with("--") {
                return Err(format!("Unknown option {arg}.\n{USAGE}"));
            } else {
                parsed.positional.push(arg);
            }
        }
        Ok(parsed)
    }

    fn one_positional(&self) -> Result<&'a str, String> {
        match self.positional[..] {
            [one] => Ok(one),
            _ => Err(USAGE.into()),
        }
    }

    fn no_positional(&self) -> Result<(), String> {
        if self.positional.is_empty() {
            Ok(())
        } else {
            Err(USAGE.into())
        }
    }

    fn value(&self, flag: &str) -> Option<&'a str> {
        self.values
            .iter()
            .rev()
            .find(|(f, _)| *f == flag)
            .map(|(_, v)| *v)
    }

    fn has(&self, switch: &str) -> bool {
        self.switches.contains(&switch)
    }
}
