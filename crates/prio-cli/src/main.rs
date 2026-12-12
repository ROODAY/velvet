//! `prio`: development CLI over the prio-core engine.

mod account_cmd;
mod files;
mod prompt;

use account_cmd::{LoginArgs, LoginMode, SyncMode};
use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use clap::{Parser, Subcommand};
use files::{
    KEY_FILE, LAST_CLIENT_FILE, ServerSetting, create_data_dir, read_key_file, read_last_client,
    read_server, write_key, write_last_client, write_server,
};
use prio_core::engine::{Command, CommandOutput, Engine, EngineConfig};
use prio_core::index::Index;
use prio_core::join::JoinMode;
use prio_core::sync::{ServerProbe, ServerUrl, SyncKey, SyncOutcome, check_moved, probe};
use prio_core::views;
use prio_core::{
    ListKey, MoveTo, NewTask, PrioError, RepeatRule, SortMode, TaskId, TaskItem, TaskPatch,
    TaskStatus, When,
};
use std::path::{Path, PathBuf};

const MIN_ID_PREFIX: usize = 6;

#[derive(Parser)]
#[command(name = "prio", version, about = "Prio development CLI")]
struct Cli {
    /// Data directory.
    #[arg(long, env = "PRIO_DATA", global = true)]
    data: Option<PathBuf>,
    /// Print view models and outputs as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List all lists.
    Lists,
    /// Show a list (default: My Tasks).
    Show {
        list: Option<String>,
    },
    /// Show starred tasks.
    Starred,
    /// Add a task.
    Add {
        title: String,
        #[arg(long)]
        list: Option<String>,
        #[arg(long)]
        parent: Option<String>,
        #[arg(long, default_value = "")]
        details: String,
        /// YYYY-MM-DD or YYYY-MM-DDTHH:MM (local time).
        #[arg(long)]
        date: Option<String>,
        /// YYYY-MM-DD.
        #[arg(long)]
        deadline: Option<String>,
        #[arg(long)]
        star: bool,
        #[arg(long)]
        repeat: Option<String>,
    },
    /// Edit a task.
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        details: Option<String>,
        #[arg(long, conflicts_with = "no_date")]
        date: Option<String>,
        #[arg(long)]
        no_date: bool,
        /// YYYY-MM-DD.
        #[arg(long, conflicts_with = "no_deadline")]
        deadline: Option<String>,
        #[arg(long)]
        no_deadline: bool,
        #[arg(long, conflicts_with = "unstar")]
        star: bool,
        #[arg(long)]
        unstar: bool,
        #[arg(long, conflicts_with = "no_repeat")]
        repeat: Option<String>,
        #[arg(long)]
        no_repeat: bool,
    },
    Done {
        id: String,
    },
    Undone {
        id: String,
    },
    Rm {
        id: String,
    },
    /// Move a task to another list, parent or position.
    Mv {
        id: String,
        #[arg(long)]
        list: Option<String>,
        #[arg(long, conflicts_with = "top")]
        parent: Option<String>,
        #[arg(long)]
        top: bool,
        #[arg(long)]
        after: Option<String>,
    },
    ClearCompleted {
        list: Option<String>,
    },
    Undo,
    /// Set a list's sort: my_order, date, deadline, starred_recently or title.
    Sort {
        list: String,
        mode: String,
    },
    ListCreate {
        name: String,
    },
    ListRename {
        list: String,
        name: String,
    },
    ListDelete {
        list: String,
    },
    /// Sync with the server. A signed-in device syncs through its session
    /// (or `PRIO_TOKEN`); otherwise a legacy sync key is used.
    Sync {
        /// Legacy sync key, for a device that isn't signed in. Prefer
        /// PRIO_SYNC_KEY or a saved key: arguments are visible to other users
        /// and in shell history.
        #[arg(long, env = "PRIO_SYNC_KEY", hide_env_values = true, hide = true)]
        key: Option<String>,
        /// After "this server's tasks don't match": take the server's tasks
        /// and add this device's unsynced changes on top.
        #[arg(long, conflicts_with = "keep_server")]
        rejoin: bool,
        /// After "this server's tasks don't match": discard this device's
        /// tasks and take the server's.
        #[arg(long)]
        keep_server: bool,
    },
    /// Sign in to a Prio server. Asks for the password, then the encryption
    /// key (24 words or the key) unless this device has it; an empty key
    /// answer on an account with no tasks creates a key and shows its words.
    Login {
        /// The server. Default: the saved one.
        #[arg(long)]
        server: Option<String>,
        /// The account's email. Default: asked.
        #[arg(long)]
        email: Option<String>,
        /// Read the key from piped stdin (for scripts); needs --email. The
        /// password is then typed on the terminal. With no terminal at all,
        /// stdin's first line is the password and the next line the key.
        #[arg(long)]
        key_stdin: bool,
        /// This device's name in the account's device list.
        #[arg(long)]
        device_name: Option<String>,
        /// Upload this device's tasks to an account with no tasks on this server.
        #[arg(long, conflicts_with_all = ["merge", "keep_local", "keep_server", "rejoin"])]
        upload: bool,
        /// Keep both sides' tasks.
        #[arg(long, conflicts_with_all = ["keep_local", "keep_server", "rejoin"])]
        merge: bool,
        /// Replace the tasks on the server and your other devices with this device's.
        #[arg(long, conflicts_with_all = ["keep_server", "rejoin"])]
        keep_local: bool,
        /// Discard this device's tasks and take the server's.
        #[arg(long, conflicts_with = "rejoin")]
        keep_server: bool,
        /// Same account, new history: take the server's tasks and add this
        /// device's unsynced changes on top.
        #[arg(long)]
        rejoin: bool,
    },
    /// Sign out: revokes this device's session. The tasks and the key stay,
    /// so signing back in needs only the password.
    Logout {
        /// Also delete this device's tasks, key and settings.
        #[arg(long)]
        remove_data: bool,
        /// Don't ask before removing data.
        #[arg(long)]
        yes: bool,
    },
    /// Set up this device with a pairing code from a signed-in device
    /// (`prio pair` there, or Settings → Devices → Set up another device).
    /// No password or key to type. An older `prio://join` link signs in
    /// instead (`prio login`) with its key.
    Join {
        /// The code. Leave it out (or `-`) to paste it at a hidden prompt:
        /// arguments are visible to other users and in shell history.
        code: Option<String>,
        /// This device's name in the account's device list.
        #[arg(long)]
        device_name: Option<String>,
        /// Keep both sides' tasks.
        #[arg(long, conflicts_with_all = ["keep_local", "keep_server", "rejoin"])]
        merge: bool,
        /// Replace the tasks on the server and your other devices with this device's.
        #[arg(long, conflicts_with_all = ["keep_server", "rejoin"])]
        keep_local: bool,
        /// Discard this device's tasks and take the server's.
        #[arg(long, conflicts_with = "rejoin")]
        keep_server: bool,
        /// Same tasks under a new key: take the server's tasks and add this
        /// device's unsynced changes on top.
        #[arg(long)]
        rejoin: bool,
    },
    /// Show a pairing code for setting up another device (`prio join`
    /// there). It carries the encryption key and works once, for 10 minutes.
    Pair,
    /// Show the account this device is signed in to (never the key), or
    /// delete it.
    Account {
        #[command(subcommand)]
        cmd: Option<AccountCmd>,
    },
    /// Change the account's password. Every other device and token is
    /// signed out, except those kept with `--keep`.
    Password {
        /// The id (from `prio devices`) of a device or token to keep signed
        /// in. Repeatable.
        #[arg(long = "keep", value_name = "ID")]
        keep: Vec<i64>,
    },
    /// List the account's devices and tokens (`*` is this device), or sign
    /// one out.
    Devices {
        #[command(subcommand)]
        cmd: Option<DevicesCmd>,
    },
    /// Create or remove agent tokens (for `PRIO_TOKEN`).
    Token {
        #[command(subcommand)]
        cmd: TokenCmd,
    },
    /// Show or replace the encryption key.
    Key {
        #[command(subcommand)]
        cmd: KeyCmd,
    },
    /// Turn Allow Taskwarrior on (shows Taskwarrior's settings) or off.
    Taskwarrior {
        #[arg(value_enum)]
        state: OnOff,
    },
    /// Show the sync server, or set it. Setting probes the address first.
    Server {
        url: Option<String>,
        /// Save the server and upload this device's tasks to it (for a server
        /// that has no data for your account).
        #[arg(long, requires = "url")]
        upload: bool,
    },
    /// Legacy, for the web and Android e2e harnesses until plans 3–4.
    ///
    /// Generates a new sync key, saves it and prints it once. The key's
    /// server is the saved one, or `--server` (which is saved).
    #[command(hide = true)]
    KeyGenerate {
        #[arg(long)]
        server: Option<String>,
    },
    /// Legacy, for the web and Android e2e harnesses until plans 3–4.
    ///
    /// Shows the sync server and account (client) id. Never the secret.
    #[command(hide = true)]
    KeyInfo,
    /// Legacy, for the web and Android e2e harnesses until plans 3–4.
    ///
    /// Saves an existing sync key.
    #[command(hide = true)]
    KeySet {
        /// The key, or `-` to read it from stdin (recommended: arguments are
        /// visible to other users and in shell history).
        key: String,
    },
    ImportGoogle {
        file: PathBuf,
    },
    Export,
    Reminders {
        #[arg(long, default_value_t = 24)]
        hours: i64,
    },
}

#[derive(Subcommand)]
enum AccountCmd {
    /// Delete the account and its tasks on the server. This device keeps
    /// its tasks and its key. Asks for the password.
    Delete {
        /// Don't ask before deleting.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum DevicesCmd {
    /// Sign a device or token out (its id from `prio devices`).
    Revoke { id: i64 },
}

#[derive(Subcommand)]
enum TokenCmd {
    /// Create an agent token and print it once, with the settings an agent
    /// needs besides the key.
    Create {
        /// What the token is for (1 to 100 characters).
        name: String,
        /// A scope besides `sync` (always included): account:read,
        /// devices:write, tokens:write, pair, taskwarrior. Repeatable.
        #[arg(long = "scope", value_name = "SCOPE")]
        scopes: Vec<String>,
        /// 30 or 90 (days), or a date (YYYY-MM-DD): the last day the token
        /// works, in your local time. Default: never.
        #[arg(long)]
        expires: Option<String>,
    },
    /// Remove an agent token (its id from `prio devices`).
    Rm { id: i64 },
}

#[derive(Subcommand)]
enum KeyCmd {
    /// Print the encryption key (24 words). Anyone who sees it can read
    /// your tasks, so it needs `--yes-show-key`.
    Show {
        #[arg(long)]
        yes_show_key: bool,
        /// The 43-character form (for Taskwarrior's sync.encryption_secret).
        #[arg(long)]
        raw: bool,
    },
    /// Replace the encryption key: uploads this device's tasks under a new
    /// one and shows its words. Other devices are signed out. Protects
    /// future data only.
    Rotate {
        /// Drop a key replacement that didn't finish.
        #[arg(long, conflicts_with = "yes")]
        abort: bool,
        /// Don't ask before replacing the key.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

fn main() {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = i32::from(e.use_stderr());
            let _ = e.print();
            std::process::exit(code);
        }
    };
    let json = cli.json;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    if let Err(e) = rt.block_on(run(cli)) {
        let msg = format!("{e:#}");
        if json {
            eprintln!("{}", serde_json::json!({ "error": msg }));
        } else {
            eprintln!("error: {msg}");
        }
        std::process::exit(1);
    }
}

fn data_dir(cli: &Cli) -> Result<PathBuf> {
    if let Some(d) = &cli.data {
        return Ok(d.clone());
    }
    let dirs = directories::BaseDirs::new().context("cannot determine the platform data dir")?;
    Ok(dirs.data_dir().join("prio-cli"))
}

fn print_json<T: serde::Serialize>(v: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

async fn run(cli: Cli) -> Result<()> {
    let dir = data_dir(&cli)?;
    let json = cli.json;
    backfill_last_client(&dir);
    // Commands that set the server again are the way out of a damaged
    // setting. Commands that need the server stop; local ones only warn.
    if files::server_setting_damaged(&dir) {
        let sets_server = matches!(
            cli.cmd,
            Cmd::Server { url: Some(_), .. } | Cmd::Login { .. } | Cmd::Logout { .. }
        );
        let needs_server = matches!(
            cli.cmd,
            Cmd::Sync { .. }
                | Cmd::Join { .. }
                | Cmd::Pair
                | Cmd::Account { .. }
                | Cmd::Password { .. }
                | Cmd::Devices { .. }
                | Cmd::Token { .. }
                | Cmd::Key { .. }
                | Cmd::Taskwarrior { .. }
                | Cmd::Server { .. }
                | Cmd::KeyGenerate { .. }
        );
        if needs_server && !sets_server {
            bail!("the server setting is unreadable: run prio server <url>");
        }
        if !sets_server {
            eprintln!("warning: the server setting is unreadable: run prio server <url>");
        }
    }
    fill_server(&dir);
    match cli.cmd {
        // Key commands never need the engine.
        Cmd::KeyGenerate { server } => {
            let server = match server {
                Some(s) => ServerUrl::parse(&s)?,
                None => read_server(&dir).ok_or_else(no_server)?.url,
            };
            let encoded = SyncKey::generate(server.as_str()).encode();
            write_key(&dir, &encoded, true)?;
            write_server(&dir, &server, None)?;
            println!("{encoded}");
            Ok(())
        }
        Cmd::KeyInfo => {
            let client_id = account_cmd::shown_client_id(&dir)?;
            let server = account_cmd::shown_server(&dir).map(|s| s.to_string());
            if json {
                return print_json(&serde_json::json!({
                    "server": server,
                    "client_id": client_id,
                }));
            }
            println!("server: {}", server.as_deref().unwrap_or("none"));
            println!("client id: {client_id}");
            Ok(())
        }
        Cmd::Logout { remove_data, yes } => account_cmd::logout(&dir, json, remove_data, yes).await,
        Cmd::Pair => account_cmd::pair(&dir, json).await,
        Cmd::Account { cmd: None } => account_cmd::account(&dir, json).await,
        Cmd::Account {
            cmd: Some(AccountCmd::Delete { yes }),
        } => account_cmd::account_delete(&dir, json, yes).await,
        Cmd::Password { keep } => account_cmd::password(&dir, json, &keep).await,
        Cmd::Devices { cmd: None } => account_cmd::devices(&dir, json).await,
        Cmd::Devices {
            cmd: Some(DevicesCmd::Revoke { id }),
        } => account_cmd::devices_revoke(&dir, json, id).await,
        Cmd::Token {
            cmd:
                TokenCmd::Create {
                    name,
                    scopes,
                    expires,
                },
        } => account_cmd::token_create(&dir, json, &name, &scopes, expires.as_deref()).await,
        Cmd::Token {
            cmd: TokenCmd::Rm { id },
        } => account_cmd::token_rm(&dir, json, id).await,
        Cmd::Key {
            cmd: KeyCmd::Show { yes_show_key, raw },
        } => account_cmd::key_show(&dir, json, yes_show_key, raw),
        Cmd::Taskwarrior { state } => {
            account_cmd::taskwarrior(&dir, json, matches!(state, OnOff::On)).await
        }
        Cmd::KeySet { key } => {
            let key = if key == "-" {
                let mut buf = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
                    .context("cannot read the key from stdin")?;
                buf.trim().to_string()
            } else {
                key
            };
            SyncKey::decode(&key)?;
            write_key(&dir, &key, false)?;
            fill_server(&dir);
            println!("sync key saved");
            Ok(())
        }
        cmd => {
            create_data_dir(&dir)?;
            let cfg = EngineConfig::local();
            let engine = Engine::open_sqlite(dir.clone(), cfg).await?;
            run_engine(&engine, &dir, json, cmd).await
        }
    }
}

async fn run_engine(engine: &Engine, dir: &Path, json: bool, cmd: Cmd) -> Result<()> {
    let idx = engine.snapshot();
    let tz = idx.tz;
    let today = Utc::now().with_timezone(&tz).date_naive();
    let exec = |c: Command| async move { engine.exec(c).await };
    // Runs a command and prints its output.
    let report = |out: CommandOutput, human: &str| -> Result<()> {
        if json {
            print_json(&out)
        } else {
            match out {
                CommandOutput::Task(id) => println!("{id}"),
                _ => println!("{human}"),
            }
            Ok(())
        }
    };
    match cmd {
        Cmd::Lists => {
            let lists = views::lists(&idx, today);
            if json {
                return print_json(&lists);
            }
            for l in lists {
                println!("{} ({})", l.name, l.open_count);
            }
        }
        Cmd::Show { list } => {
            let key = match list {
                Some(l) => resolve_list(&idx, &l)?,
                None => ListKey::MyTasks,
            };
            let view = views::list_view(&idx, &key, today)?;
            if json {
                return print_json(&view);
            }
            for node in &view.open {
                println!("{}", format_task(&node.task, tz));
                for sub in &node.subtasks {
                    println!("  {}", format_task(sub, tz));
                }
            }
            if !view.completed.is_empty() {
                println!("Completed ({})", view.completed.len());
                for t in &view.completed {
                    println!("{}", format_task(t, tz));
                }
            }
        }
        Cmd::Starred => {
            let tasks = views::starred_view(&idx, today);
            if json {
                return print_json(&tasks);
            }
            for t in &tasks {
                println!("{}", format_task(t, tz));
            }
        }
        Cmd::Add {
            title,
            list,
            parent,
            details,
            date,
            deadline,
            star,
            repeat,
        } => {
            let parent = parent.map(|p| resolve_id(&idx, &p)).transpose()?;
            let list = match (list, parent) {
                (Some(l), _) => resolve_list(&idx, &l)?,
                (None, Some(p)) => idx
                    .task(p)
                    .map(|t| t.list.clone())
                    .ok_or_else(|| anyhow!("no task matches the parent"))?,
                (None, None) => ListKey::MyTasks,
            };
            let out = exec(Command::AddTask(NewTask {
                list,
                parent,
                title,
                details,
                when: date.map(|d| parse_when(&d, tz)).transpose()?,
                deadline: deadline.map(|d| parse_deadline(&d)).transpose()?,
                starred: star,
                repeat: repeat.map(|r| RepeatRule::from_rrule(&r, tz)).transpose()?,
            }))
            .await?;
            report(out, "added")?;
        }
        Cmd::Edit {
            id,
            title,
            details,
            date,
            no_date,
            deadline,
            no_deadline,
            star,
            unstar,
            repeat,
            no_repeat,
        } => {
            let id = resolve_id(&idx, &id)?;
            let patch = TaskPatch {
                title,
                details,
                when: if no_date {
                    Some(None)
                } else {
                    date.map(|d| parse_when(&d, tz).map(Some)).transpose()?
                },
                deadline: if no_deadline {
                    Some(None)
                } else {
                    deadline.map(|d| parse_deadline(&d).map(Some)).transpose()?
                },
                starred: if star {
                    Some(true)
                } else if unstar {
                    Some(false)
                } else {
                    None
                },
                repeat: if no_repeat {
                    Some(None)
                } else {
                    repeat
                        .map(|r| RepeatRule::from_rrule(&r, tz).map(Some))
                        .transpose()?
                },
            };
            report(exec(Command::UpdateTask { id, patch }).await?, "updated")?;
        }
        Cmd::Done { id } => {
            let id = resolve_id(&idx, &id)?;
            report(exec(Command::Complete { id }).await?, "done")?;
        }
        Cmd::Undone { id } => {
            let id = resolve_id(&idx, &id)?;
            report(exec(Command::Uncomplete { id }).await?, "reopened")?;
        }
        Cmd::Rm { id } => {
            let id = resolve_id(&idx, &id)?;
            report(exec(Command::DeleteTask { id }).await?, "deleted")?;
        }
        Cmd::Mv {
            id,
            list,
            parent,
            top,
            after,
        } => {
            let id = resolve_id(&idx, &id)?;
            let current = idx
                .task(id)
                .ok_or_else(|| anyhow!("no task matches"))?
                .clone();
            let parent_id = parent.map(|p| resolve_id(&idx, &p)).transpose()?;
            let after = after.map(|a| resolve_id(&idx, &a)).transpose()?;
            let list = match (list, parent_id) {
                (Some(l), _) => resolve_list(&idx, &l)?,
                (None, Some(p)) => idx.task(p).map(|t| t.list.clone()).unwrap_or(current.list),
                (None, None) => current.list,
            };
            let parent = if top {
                None
            } else {
                parent_id.or_else(|| keep_parent(&idx, id, &list))
            };
            let to = MoveTo {
                list,
                parent,
                after,
            };
            report(exec(Command::MoveTask { id, to }).await?, "moved")?;
        }
        Cmd::ClearCompleted { list } => {
            let list = match list {
                Some(l) => resolve_list(&idx, &l)?,
                None => ListKey::MyTasks,
            };
            report(
                exec(Command::DeleteCompleted { list }).await?,
                "completed tasks cleared",
            )?;
        }
        Cmd::Sort { list, mode } => {
            let list = resolve_list(&idx, &list)?;
            let sort = match mode.trim() {
                "my_order" => SortMode::MyOrder,
                "date" => SortMode::Date,
                "deadline" => SortMode::Deadline,
                "starred_recently" => SortMode::StarredRecently,
                "title" => SortMode::Title,
                _ => bail!("unknown sort; use my_order, date, deadline, starred_recently or title"),
            };
            report(exec(Command::SetListSort { list, sort }).await?, "sort set")?;
        }
        Cmd::Undo => {
            report(exec(Command::Undo).await?, "undone")?;
        }
        Cmd::ListCreate { name } => {
            report(exec(Command::CreateList { name }).await?, "list created")?;
        }
        Cmd::ListRename { list, name } => {
            let list = resolve_list(&idx, &list)?;
            report(
                exec(Command::RenameList { list, name }).await?,
                "list renamed",
            )?;
        }
        Cmd::ListDelete { list } => {
            let list = resolve_list(&idx, &list)?;
            report(exec(Command::DeleteList { list }).await?, "list deleted")?;
        }
        Cmd::Server { url: None, .. } => {
            let server = account_cmd::shown_server(dir).ok_or_else(no_server)?;
            if json {
                print_json(&serde_json::json!({ "server": server.as_str() }))?;
            } else {
                println!("{server}");
            }
        }
        Cmd::Server {
            url: Some(url),
            upload,
        } => {
            if let Some(e) = account_cmd::server_change_refused(dir) {
                return Err(e);
            }
            let url = ServerUrl::parse(&url)?;
            let key = read_key_file(dir)
                .ok()
                .and_then(|k| SyncKey::decode(&k).ok());
            let id = key
                .as_ref()
                .map_or_else(uuid::Uuid::new_v4, |k| k.client_id);
            let found = probe(&url, id).await;
            let sentence = probe_sentence(found);
            match found {
                ServerProbe::HasData | ServerProbe::NoData => {}
                _ => bail!("{sentence}"),
            }
            if found == ServerProbe::NoData && !upload && read_last_client(dir).is_some() {
                bail!(
                    "{sentence} This device has synced before: run `prio server <url> --upload` to upload its tasks."
                );
            }
            if !upload {
                refuse_if_upload_pending(engine, &url).await?;
            }
            if !json {
                println!("{sentence}");
            }
            write_server(dir, &url, None)?;
            // With --json the probe and the sync's outcome are one document.
            let mut doc = serde_json::json!({ "probe": found });
            if upload {
                let key = key.ok_or_else(|| anyhow!("no sync key: use key-generate or key-set"))?;
                engine
                    .upload_to_server(key.config(&url, false))
                    .await
                    .map_err(explain)?;
                write_last_client(dir, key.client_id);
                write_server(dir, &url, Some(Utc::now()))?;
            } else if key.is_some() {
                let o = sync_saved(engine, dir, None).await?;
                if !json {
                    println!("{}", sync_summary(&o));
                }
                doc["changed"] = o.changed.into();
                doc["sent"] = o.sent.into();
            }
            if json {
                print_json(&doc)?;
            }
        }
        Cmd::Sync {
            key,
            rejoin,
            keep_server,
        } => {
            let mode = if rejoin {
                SyncMode::Rejoin
            } else if keep_server {
                SyncMode::KeepServer
            } else {
                SyncMode::Plain
            };
            let has_session = dir.join(files::SESSION_FILE).exists()
                || std::env::var("PRIO_TOKEN").is_ok_and(|v| !v.trim().is_empty());
            if key.is_some() && has_session {
                bail!(
                    "This device is signed in, so it syncs with its session: `--key` and PRIO_SYNC_KEY are for devices that aren't. Unset PRIO_SYNC_KEY, or run `prio logout` first."
                );
            }
            match account_cmd::session_sync(dir).await? {
                Some(s) => account_cmd::sync(engine, dir, json, s, mode).await?,
                None if dir.join(files::ACCOUNT_FILE).exists() && key.is_none() => {
                    bail!("This device is signed out. Run `prio login`.")
                }
                None => {
                    if mode != SyncMode::Plain {
                        bail!(
                            "--rejoin and --keep-server need a signed-in device. Run `prio login`."
                        );
                    }
                    if key.is_none() && !dir.join(KEY_FILE).exists() {
                        bail!("This device isn't signed in. Run `prio login`.");
                    }
                    eprintln!(
                        "This device isn't signed in; it syncs with a bare key. Run `prio login`."
                    );
                    let o = sync_saved(engine, dir, key).await?;
                    if json {
                        print_json(&serde_json::json!({ "changed": o.changed, "sent": o.sent }))?;
                    } else {
                        println!("{}", sync_summary(&o));
                    }
                }
            }
        }
        Cmd::Login {
            server,
            email,
            key_stdin,
            device_name,
            upload,
            merge,
            keep_local,
            keep_server,
            rejoin,
        } => {
            let mode = if upload {
                Some(LoginMode::Upload)
            } else if merge {
                Some(LoginMode::Join(JoinMode::Merge))
            } else if keep_local {
                Some(LoginMode::Join(JoinMode::KeepLocal))
            } else if keep_server {
                Some(LoginMode::Join(JoinMode::KeepRemote))
            } else if rejoin {
                Some(LoginMode::Join(JoinMode::Rejoin))
            } else {
                None
            };
            let args = LoginArgs {
                server,
                email,
                key_stdin,
                device_name,
                mode,
                key: None,
                paired: false,
            };
            account_cmd::login(engine, dir, json, args).await?;
        }
        Cmd::Join {
            code,
            device_name,
            merge,
            keep_local,
            keep_server,
            rejoin,
        } => {
            let mode = if merge {
                Some(JoinMode::Merge)
            } else if keep_local {
                Some(JoinMode::KeepLocal)
            } else if keep_server {
                Some(JoinMode::KeepRemote)
            } else if rejoin {
                Some(JoinMode::Rejoin)
            } else {
                None
            };
            account_cmd::join(engine, dir, json, code, device_name, mode).await?;
        }
        Cmd::Key {
            cmd: KeyCmd::Rotate { abort: false, yes },
        } => account_cmd::key_rotate(engine, dir, json, yes).await?,
        Cmd::Key {
            cmd: KeyCmd::Rotate { abort: true, .. },
        } => account_cmd::key_rotate_abort(engine, dir, json).await?,
        Cmd::ImportGoogle { file } => {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            match exec(Command::ImportGoogle { json: text }).await? {
                CommandOutput::Import(r) => {
                    if json {
                        return print_json(&serde_json::json!({
                            "lists_created": r.lists_created,
                            "tasks_created": r.tasks_created,
                            "tasks_updated": r.tasks_updated,
                            "skipped": r.skipped,
                            "repeats": r.repeats,
                        }));
                    }
                    println!(
                        "imported: {} lists created, {} tasks created, {} tasks updated, {} skipped",
                        r.lists_created, r.tasks_created, r.tasks_updated, r.skipped
                    );
                    if !r.repeats.is_empty() {
                        println!("Re-create these repeats by hand: {}", r.repeats.join(", "));
                    }
                }
                other => bail!("unexpected output: {other:?}"),
            }
        }
        Cmd::Export => match exec(Command::ExportJson).await? {
            CommandOutput::Export(s) => println!("{s}"),
            other => bail!("unexpected output: {other:?}"),
        },
        Cmd::Reminders { hours } => {
            let from = Utc::now();
            if hours < 0 {
                bail!("--hours must not be negative");
            }
            let to = chrono::Duration::try_hours(hours)
                .and_then(|d| from.checked_add_signed(d))
                .ok_or_else(|| anyhow!("--hours is too large"))?;
            let at = NaiveTime::from_hms_opt(9, 0, 0);
            let items = views::reminders(&idx, from, to, at);
            if json {
                return print_json(&items);
            }
            for r in &items {
                let when = r.fire_at.with_timezone(&tz).format("%Y-%m-%d %H:%M");
                println!("{when} {} {}", short_id(r.task), r.title);
            }
        }
        Cmd::KeyGenerate { .. }
        | Cmd::KeySet { .. }
        | Cmd::KeyInfo
        | Cmd::Logout { .. }
        | Cmd::Pair
        | Cmd::Account { .. }
        | Cmd::Password { .. }
        | Cmd::Devices { .. }
        | Cmd::Token { .. }
        | Cmd::Taskwarrior { .. }
        | Cmd::Key {
            cmd: KeyCmd::Show { .. },
        } => {
            unreachable!("handled in run")
        }
    }
    Ok(())
}

fn no_server() -> anyhow::Error {
    anyhow!("no server set: run `prio login --server <url>`")
}

/// An empty server setting takes the saved key's URL. Offline, best effort.
fn fill_server(dir: &Path) {
    if read_server(dir).is_some() || files::server_setting_damaged(dir) {
        return;
    }
    let url = read_key_file(dir)
        .ok()
        .and_then(|k| SyncKey::decode(&k).ok())
        .and_then(|k| ServerUrl::parse(&k.url).ok());
    if let Some(url) = url {
        let _ = write_server(dir, &url, None);
    }
}

fn probe_sentence(p: ServerProbe) -> &'static str {
    match p {
        ServerProbe::HasData => "This server has your account's data.",
        ServerProbe::NoData => "No Prio data for your account at this address.",
        ServerProbe::Refused => "This server refuses your account.",
        ServerProbe::NotASyncServer => "That address isn't a Prio sync server.",
        ServerProbe::Unreachable => "Couldn't reach that address.",
    }
}

/// The CLI's words for an error: an unfinished upload says how to finish it
/// or leave it; anything else is the core's message.
fn explain(e: PrioError) -> anyhow::Error {
    match e {
        PrioError::UploadPending(url) => anyhow!(
            "This device's upload to {url} hasn't finished. Run `prio server {url} --upload` to retry it, or `prio login --server <url> --keep-server` to use a server's tasks instead (this device's tasks are replaced)"
        ),
        e => e.into(),
    }
}

/// Refuses, before anything is saved, to point this device at `server`
/// while an upload to another server is unfinished (the core would refuse
/// the sync anyway; this keeps the setting on the upload's server).
async fn refuse_if_upload_pending(engine: &Engine, server: &ServerUrl) -> Result<()> {
    match engine.pending_upload().await? {
        Some(p) if p != server.as_str() => Err(explain(PrioError::UploadPending(p))),
        _ => Ok(()),
    }
}

/// The host (and port) of a server URL, for messages.
fn host_of(url: &ServerUrl) -> &str {
    let rest = url.as_str().split_once("://").map_or("", |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

/// Syncs with the saved server (or the key's, if none is saved) and returns
/// the outcome. First asks whether the server moved, if that was last done
/// over a day ago or the last sync failed.
async fn sync_saved(engine: &Engine, dir: &Path, key: Option<String>) -> Result<SyncOutcome> {
    let encoded = match key {
        Some(k) => k,
        None => read_key_file(dir)?,
    };
    let key = SyncKey::decode(&encoded)?;
    if let Some(last) = read_last_client(dir)
        && last != key.client_id
    {
        bail!(
            "this key belongs to a different account than the one this device last synced with: run `prio login` to switch accounts"
        );
    }
    let mut setting = match read_server(dir) {
        Some(s) => s,
        None => ServerSetting {
            url: ServerUrl::parse(&key.url)?,
            checked: None,
        },
    };
    let now = Utc::now();
    let due = setting
        .checked
        .is_none_or(|t| t > now || now - t > chrono::Duration::days(1));
    if due {
        // An unreachable server answers `None`, so the check is marked done
        // here; a sync that then fails clears the mark again (below).
        // Any error means "couldn't ask": it neither moves nor marks it done.
        if let Ok(found) = check_moved(&setting.url, key.client_id).await {
            if let Some(new) = found {
                eprintln!(
                    "Your server moved to {}. Prio now syncs there.",
                    host_of(&new)
                );
                setting.url = new;
            }
            setting.checked = Some(now);
        }
    }
    write_server(dir, &setting.url, setting.checked)?;
    let outcome = match engine.sync(key.config(&setting.url, false)).await {
        Ok(o) => o,
        Err(e) => {
            // Ask again next time.
            let _ = write_server(dir, &setting.url, None);
            return Err(match e {
                PrioError::UnknownAccount(_) => anyhow!(
                    "This server doesn't have your account. Run `prio server <url> --upload` to upload this device's tasks"
                ),
                PrioError::HistoryMismatch(_) => anyhow!(
                    "This server's tasks don't match this device's. Run `prio login` to choose which to keep"
                ),
                e => explain(e),
            });
        }
    };
    write_last_client(dir, key.client_id);
    Ok(outcome)
}

/// What a sync did, in words.
fn sync_summary(outcome: &SyncOutcome) -> &'static str {
    match (outcome.sent, outcome.changed) {
        (true, true) => "synced (changes sent and received)",
        (true, false) => "synced (changes sent)",
        (false, true) => "synced (changes received)",
        (false, false) => "synced (no changes)",
    }
}

/// Data dirs that synced before `last_client_id` existed have a key but no
/// record of the account. Record it from the stored key, before any command
/// can replace the key. Best effort: an unreadable or invalid key is left for
/// the command that needs it to report.
fn backfill_last_client(dir: &Path) {
    if dir.join(LAST_CLIENT_FILE).exists() {
        return;
    }
    let Ok(encoded) = std::fs::read_to_string(dir.join(KEY_FILE)) else {
        return;
    };
    if let Ok(key) = SyncKey::decode(encoded.trim()) {
        write_last_client(dir, key.client_id);
    }
}

/// Parent to keep when moving to `list` without `--parent`/`--top`: the
/// current parent only if the list is unchanged.
fn keep_parent(idx: &Index, id: TaskId, list: &ListKey) -> Option<TaskId> {
    let t = idx.task(id)?;
    (t.list == *list).then_some(t.parent).flatten()
}

fn short_id(id: TaskId) -> String {
    id.to_string().chars().take(8).collect()
}

fn format_when(d: &When, tz: Tz) -> String {
    match d {
        When::AllDay(date) => date.format("%Y-%m-%d").to_string(),
        When::At(at) => at.with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string(),
    }
}

fn format_task(t: &TaskItem, tz: Tz) -> String {
    let mut s = format!(
        "{} [{}] {}",
        short_id(t.id),
        if t.completed { "x" } else { " " },
        t.title
    );
    if let Some(d) = &t.when {
        s.push_str(&format!(" ({})", format_when(d, tz)));
    }
    if let Some(d) = t.deadline {
        s.push_str(&format!(" [due {}]", d.format("%Y-%m-%d")));
    }
    if t.starred {
        s.push_str(" \u{2605}");
    }
    s
}

/// `YYYY-MM-DD` (all day) or `YYYY-MM-DDTHH:MM` (local time in `tz`).
fn parse_when(s: &str, tz: Tz) -> Result<When> {
    let bad = || anyhow!("invalid date; use YYYY-MM-DD or YYYY-MM-DDTHH:MM (zero-padded)");
    if let Some(d) = strict_date(s) {
        return Ok(When::AllDay(d));
    }
    if !s.is_char_boundary(10) || strict_date(&s[..10]).is_none() {
        return Err(bad());
    }
    let naive = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").map_err(|_| bad())?;
    let at: DateTime<Utc> = match tz.from_local_datetime(&naive) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(..) => bail!("that local time is ambiguous (DST overlap)"),
        LocalResult::None => bail!("that local time does not exist in the time zone"),
    };
    Ok(When::At(at))
}

/// Exactly `YYYY-MM-DD`: 10 chars with `-` at 4 and 7, then a real date.
fn strict_date(s: &str) -> Option<NaiveDate> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

fn parse_deadline(s: &str) -> Result<NaiveDate> {
    strict_date(s).ok_or_else(|| anyhow!("invalid deadline; use YYYY-MM-DD (zero-padded)"))
}

fn resolve_list(idx: &Index, arg: &str) -> Result<ListKey> {
    let want = arg.trim().to_lowercase();
    let today = Utc::now().with_timezone(&idx.tz).date_naive();
    let mut found = views::lists(idx, today)
        .into_iter()
        .filter(|l| l.name.to_lowercase() == want);
    match (found.next(), found.next()) {
        (None, _) => Err(anyhow!("no list named \"{}\"", arg.trim())),
        (Some(l), None) => Ok(l.key),
        (Some(_), Some(_)) => Err(anyhow!(
            "ambiguous list name \"{}\": several lists match",
            arg.trim()
        )),
    }
}

fn resolve_id(idx: &Index, arg: &str) -> Result<TaskId> {
    resolve_prefix(
        idx.tasks
            .values()
            .filter(|t| t.status != TaskStatus::Deleted)
            .map(|t| t.id),
        arg,
    )
}

fn resolve_prefix(ids: impl Iterator<Item = TaskId>, arg: &str) -> Result<TaskId> {
    let prefix = arg.trim().to_lowercase();
    if prefix.len() < MIN_ID_PREFIX {
        bail!("task id must be at least {MIN_ID_PREFIX} characters");
    }
    let mut found = ids.filter(|id| id.to_string().starts_with(&prefix));
    match (found.next(), found.next()) {
        (None, _) => bail!("no task matches \"{prefix}\""),
        (Some(id), None) => Ok(id),
        (Some(_), Some(_)) => bail!("ambiguous id \"{prefix}\""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn ids() -> Vec<TaskId> {
        [
            "abcdef00-0000-0000-0000-000000000001",
            "abcdef11-0000-0000-0000-000000000002",
            "123456aa-0000-0000-0000-000000000003",
        ]
        .iter()
        .map(|s| TaskId(Uuid::parse_str(s).unwrap()))
        .collect()
    }

    #[test]
    fn unique_prefix_resolves() {
        let id = resolve_prefix(ids().into_iter(), "123456").unwrap();
        assert_eq!(id, ids()[2]);
        let full = resolve_prefix(ids().into_iter(), &ids()[0].to_string()).unwrap();
        assert_eq!(full, ids()[0]);
    }

    #[test]
    fn ambiguous_prefix_errors() {
        let e = resolve_prefix(ids().into_iter(), "abcdef").unwrap_err();
        assert!(e.to_string().contains("ambiguous id"), "{e}");
    }

    #[test]
    fn short_and_missing_prefixes_error() {
        let e = resolve_prefix(ids().into_iter(), "abcde").unwrap_err();
        assert!(e.to_string().contains("at least 6"), "{e}");
        let e = resolve_prefix(ids().into_iter(), "ffffff").unwrap_err();
        assert!(e.to_string().contains("no task matches"), "{e}");
    }

    #[test]
    fn parse_when_table() {
        let tz: Tz = chrono_tz::America::New_York;
        assert_eq!(
            parse_when("2026-06-01", tz).unwrap(),
            When::AllDay(NaiveDate::from_ymd_opt(2026, 6, 1).unwrap())
        );
        // 09:30 EDT = 13:30 UTC
        assert_eq!(
            parse_when("2026-06-01T09:30", tz).unwrap(),
            When::At(Utc.with_ymd_and_hms(2026, 6, 1, 13, 30, 0).unwrap())
        );
        let gap = parse_when("2026-03-08T02:30", tz).unwrap_err().to_string();
        assert!(gap.contains("does not exist"), "{gap}");
        let overlap = parse_when("2026-11-01T01:30", tz).unwrap_err().to_string();
        assert!(overlap.contains("ambiguous"), "{overlap}");
        for bad in [
            "",
            "tomorrow",
            "2026-13-01",
            "2026-06-01T25:00",
            "2026-06-01 09:30",
        ] {
            assert!(parse_when(bad, tz).is_err(), "{bad}");
        }
    }
}
