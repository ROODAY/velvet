//! Browser wrapper over prio-core. Everything crosses the boundary as JSON
//! strings in the core's serde shapes; errors are thrown as `JsError` whose
//! message is `{"kind": ..., "message": ...}`.
#![cfg(target_arch = "wasm32")]

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use futures::StreamExt;
use prio_core::engine::{Command, Engine, EngineConfig};
use prio_core::join::JoinMode;
use prio_core::reminders;
use prio_core::sync::{ServerUrl, SyncConfig, SyncKey};
use prio_core::views;
use prio_core::{ListKey, PrioError, TaskId};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;

mod account;
mod http;

type Res<T> = std::result::Result<T, JsError>;

/// The sync configuration for `key`'s account on `server`.
fn key_config(server: &str, key: &str) -> Result<SyncConfig, PrioError> {
    Ok(SyncKey::decode(key)?.config(&ServerUrl::parse(server)?, false))
}

fn js_err(e: PrioError) -> JsError {
    JsError::new(&error_body(&e).to_string())
}

/// The `{"kind", "message"}` body of an error, plus a `code` the worker
/// tells refusals apart by: the server's on an `account` error (wrong
/// credentials, a disabled account, a non-Prio answer), and `other_tasks`,
/// `no_tasks` or `choose_join` for the core's rejoin and join refusals.
fn error_body(e: &PrioError) -> serde_json::Value {
    let mut body = serde_json::json!({"kind": e.kind(), "message": e.to_string()});
    let code = match e {
        PrioError::Account { code, .. } => Some(code.as_str()),
        e if prio_core::rejoin::is_other_tasks(e) => Some("other_tasks"),
        e if prio_core::rejoin::is_no_tasks(e) => Some("no_tasks"),
        e if prio_core::engine::is_choose_join(e) => Some("choose_join"),
        _ => None,
    };
    if let Some(code) = code {
        body["code"] = serde_json::Value::String(code.to_string());
    }
    body
}

fn invalid(msg: impl std::fmt::Display) -> JsError {
    js_err(PrioError::InvalidInput(msg.to_string()))
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Res<T> {
    serde_json::from_str(json).map_err(|e| invalid(format!("bad {what}: {e}")))
}

fn today(s: &str) -> Res<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| invalid(format!("bad date {s:?}: {e}")))
}

fn last_client(id: Option<String>) -> Res<Option<uuid::Uuid>> {
    id.map(|s| uuid::Uuid::parse_str(&s).map_err(|e| invalid(format!("bad client id {s:?}: {e}"))))
        .transpose()
}

fn join_mode(mode: Option<String>) -> Res<Option<JoinMode>> {
    mode.map(|m| {
        serde_json::from_value(serde_json::Value::String(m.clone()))
            .map_err(|_| invalid(format!("bad join mode {m:?}")))
    })
    .transpose()
}

fn to_json<T: serde::Serialize>(v: &T) -> Res<String> {
    serde_json::to_string(v).map_err(|e| js_err(PrioError::Corrupt(e.to_string())))
}

fn instant(ms: f64) -> Res<DateTime<Utc>> {
    if !ms.is_finite() {
        return Err(invalid("bad timestamp"));
    }
    DateTime::from_timestamp_millis(ms as i64).ok_or_else(|| invalid("timestamp out of range"))
}

#[wasm_bindgen]
pub struct PrioWasm {
    engine: Engine,
    callback: Rc<RefCell<Option<js_sys::Function>>>,
    listening: Cell<bool>,
}

#[wasm_bindgen]
impl PrioWasm {
    /// Opens (or creates) the IndexedDB database `db_name`; `tz` is an IANA name.
    pub async fn open(db_name: String, tz: String) -> Res<PrioWasm> {
        let tz = tz
            .parse::<chrono_tz::Tz>()
            .map_err(|_| invalid(format!("unknown time zone {tz:?}")))?;
        let engine = Engine::open_indexeddb(&db_name, EngineConfig { tz })
            .await
            .map_err(js_err)?;
        Ok(PrioWasm {
            engine,
            callback: Rc::new(RefCell::new(None)),
            listening: Cell::new(false),
        })
    }

    /// Switches the time zone (IANA name); republishes only if it changed.
    #[wasm_bindgen(js_name = setTz)]
    pub async fn set_tz(&self, tz: String) -> Res<()> {
        let tz = tz
            .parse::<chrono_tz::Tz>()
            .map_err(|_| invalid(format!("unknown time zone {tz:?}")))?;
        self.engine.set_tz(tz).await.map_err(js_err)
    }

    pub async fn exec(&self, command_json: String) -> Res<String> {
        let cmd: Command = parse("command", &command_json)?;
        let out = self.engine.exec(cmd).await.map_err(js_err)?;
        to_json(&out)
    }

    pub fn lists(&self, today_str: String) -> Res<String> {
        to_json(&views::lists(&self.engine.snapshot(), today(&today_str)?))
    }

    #[wasm_bindgen(js_name = listView)]
    pub fn list_view(&self, key_json: String, today_str: String) -> Res<String> {
        let key: ListKey = parse("list key", &key_json)?;
        let v =
            views::list_view(&self.engine.snapshot(), &key, today(&today_str)?).map_err(js_err)?;
        to_json(&v)
    }

    #[wasm_bindgen(js_name = allTasks)]
    pub fn all_tasks(&self, keys_json: String, today_str: String) -> Res<String> {
        let keys: Vec<ListKey> = parse("list keys", &keys_json)?;
        to_json(&views::all_tasks(
            &self.engine.snapshot(),
            &keys,
            today(&today_str)?,
        ))
    }

    pub fn starred(&self, today_str: String) -> Res<String> {
        to_json(&views::starred_view(
            &self.engine.snapshot(),
            today(&today_str)?,
        ))
    }

    /// A `TaskItem` or `null`.
    pub fn task(&self, id: String) -> Res<String> {
        let id: TaskId = parse("task id", &to_json(&id)?)?;
        to_json(&views::task(&self.engine.snapshot(), id))
    }

    pub fn reminders(&self, from_ms: f64, to_ms: f64, all_day_minutes: Option<u32>) -> Res<String> {
        let all_day_at = match all_day_minutes {
            None => None,
            Some(m) => Some(
                NaiveTime::from_hms_opt(m / 60, m % 60, 0)
                    .ok_or_else(|| invalid("bad all-day minutes"))?,
            ),
        };
        let v = views::reminders(
            &self.engine.snapshot(),
            instant(from_ms)?,
            instant(to_ms)?,
            all_day_at,
        );
        to_json(&v)
    }

    pub fn revision(&self) -> f64 {
        self.engine.revision() as f64
    }

    /// Calls `cb(revision)` after every published snapshot. One listener per
    /// instance: calling again replaces the callback.
    #[wasm_bindgen(js_name = onChange)]
    pub fn on_change(&self, cb: js_sys::Function) {
        *self.callback.borrow_mut() = Some(cb);
        if self.listening.replace(true) {
            return;
        }
        let mut rx = self.engine.subscribe();
        let slot = self.callback.clone();
        wasm_bindgen_futures::spawn_local(async move {
            while let Some(rev) = rx.next().await {
                let cb = slot.borrow().clone();
                if let Some(cb) = cb
                    && let Err(e) = cb.call1(&JsValue::NULL, &JsValue::from_f64(rev as f64))
                {
                    web_sys::console::error_1(&e);
                }
            }
        });
    }

    /// Syncs with `server`; returns `{"changed": bool}`.
    #[wasm_bindgen(js_name = legacySync)]
    pub async fn sync(&self, server: String, key: String) -> Res<String> {
        let cfg = key_config(&server, &key).map_err(js_err)?;
        let out = self.engine.sync(cfg).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// Whether joining `key` needs a question: a `JoinCheck`. `last_client_id`
    /// is the uuid of the account this replica last synced with, or null.
    #[wasm_bindgen(js_name = legacyCheckJoin)]
    pub async fn check_join(
        &self,
        server: String,
        key: String,
        last_client_id: Option<String>,
    ) -> Res<String> {
        let cfg = key_config(&server, &key).map_err(js_err)?;
        let last = last_client(last_client_id)?;
        let check = self.engine.check_join(cfg, last).await.map_err(js_err)?;
        to_json(&check)
    }

    /// Joins `key` and syncs; returns `{"changed": bool}`. `mode` is
    /// "Merge", "KeepLocal", "KeepRemote" or null. Retry with the same
    /// arguments after a failure.
    #[wasm_bindgen(js_name = legacyJoin)]
    pub async fn join(
        &self,
        server: String,
        key: String,
        last_client_id: Option<String>,
        mode: Option<String>,
    ) -> Res<String> {
        let cfg = key_config(&server, &key).map_err(js_err)?;
        let last = last_client(last_client_id)?;
        let mode = join_mode(mode)?;
        let out = self.engine.join(cfg, last, mode).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// Uploads this replica to an empty `server` for `key`'s account; returns
    /// `{"changed": bool}`. The core refuses unless the server has no data.
    #[wasm_bindgen(js_name = legacyUploadToServer)]
    pub async fn upload_to_server(&self, server: String, key: String) -> Res<String> {
        let cfg = key_config(&server, &key).map_err(js_err)?;
        let out = self.engine.upload_to_server(cfg).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// Syncs through the session in `cfg_json` (`{server, token, client_id,
    /// key, key_format}`); returns `{"changed": bool}`.
    #[wasm_bindgen(js_name = syncSession)]
    pub async fn sync_session(&self, cfg_json: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let out = self.engine.sync(c.sync).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// `checkJoin` through a session: a `JoinCheck`.
    #[wasm_bindgen(js_name = checkJoinSession)]
    pub async fn check_join_session(
        &self,
        cfg_json: String,
        last_client_id: Option<String>,
    ) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let last = last_client(last_client_id)?;
        to_json(&self.engine.check_join(c.sync, last).await.map_err(js_err)?)
    }

    /// `join` through a session; `mode` also takes "Rejoin". Returns
    /// `{"changed": bool}`.
    #[wasm_bindgen(js_name = joinSession)]
    pub async fn join_session(
        &self,
        cfg_json: String,
        last_client_id: Option<String>,
        mode: Option<String>,
    ) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let last = last_client(last_client_id)?;
        let mode = join_mode(mode)?;
        let out = self.engine.join(c.sync, last, mode).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// Replays this device's unsynced edits onto the account's new history
    /// (after a key rotation): `{"changed": bool, "applied": n}`.
    pub async fn rejoin(&self, cfg_json: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let out = self.engine.rejoin(c.sync).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed, "applied": out.applied}).to_string())
    }

    /// `uploadToServer` through a session: `{"changed": bool}`.
    #[wasm_bindgen(js_name = uploadSession)]
    pub async fn upload_session(&self, cfg_json: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let out = self.engine.upload_to_server(c.sync).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// Starts a key rotation and uploads the account's tasks under a new key
    /// (prio-core's `rotation::prepare`): `{"pending": PendingKey,
    /// "dropped_earlier": bool}`. Keep `pending` until `rotateCommit` says
    /// what happened.
    #[wasm_bindgen(js_name = rotatePrepare)]
    pub async fn rotate_prepare(&self, cfg_json: String, password: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let api = account::api(&c.server);
        let p = prio_core::rotation::prepare(&self.engine, &api, &c.session, &password, &c.sync)
            .await
            .map_err(|e| js_err(e.error))?;
        let pending = serde_json::to_value(&p.pending)
            .map_err(|e| js_err(PrioError::Corrupt(e.to_string())))?;
        Ok(
            serde_json::json!({"pending": pending, "dropped_earlier": p.dropped_earlier})
                .to_string(),
        )
    }

    /// Empties this device's storage (unsynced changes included).
    pub async fn clear(&self) -> Res<()> {
        self.engine.clear().await.map_err(js_err)
    }

    /// The server an unfinished `uploadToServer` is for, or null. While set,
    /// syncs and joins to it retry the upload, and to any other server throw
    /// `upload_pending` (only a `KeepRemote` join goes anywhere).
    #[wasm_bindgen(js_name = pendingUpload)]
    pub async fn pending_upload(&self) -> Res<Option<String>> {
        self.engine.pending_upload().await.map_err(js_err)
    }

    /// The canonical form of a server URL (trimmed, no trailing slash); throws
    /// `invalid_input` if it is not an http(s) URL.
    #[wasm_bindgen(js_name = normalizeServer)]
    pub fn normalize_server(url: String) -> Res<String> {
        Ok(ServerUrl::parse(&url).map_err(js_err)?.as_str().to_string())
    }

    /// What `server` says about the account `client_id`: one of "has_data",
    /// "no_data", "refused", "not_a_sync_server", "unreachable".
    #[wasm_bindgen(js_name = legacyProbeServer)]
    pub async fn probe_server(server: String, client_id: String) -> Res<String> {
        let server = ServerUrl::parse(&server).map_err(js_err)?;
        let id = uuid::Uuid::parse_str(&client_id)
            .map_err(|e| invalid(format!("bad client id {client_id:?}: {e}")))?;
        let p = prio_core::sync::probe(&server, id).await;
        match serde_json::to_value(p) {
            Ok(serde_json::Value::String(s)) => Ok(s),
            _ => Err(js_err(PrioError::Corrupt("bad probe".into()))),
        }
    }

    /// The client id (uuid string) a valid key identifies its account by;
    /// store it as `lastClientId` after a successful join or sync.
    #[wasm_bindgen(js_name = legacyKeyClientId)]
    pub fn key_client_id(key: String) -> Res<String> {
        Ok(SyncKey::decode(&key).map_err(js_err)?.client_id.to_string())
    }

    #[wasm_bindgen(js_name = legacyGenerateKey)]
    pub fn generate_key(url: String) -> String {
        SyncKey::generate(&url).encode()
    }

    /// Validates a key and returns `{"url": ...}` only; the secret never leaves.
    #[wasm_bindgen(js_name = legacyCheckKey)]
    pub fn check_key(key: String) -> Res<String> {
        let k = SyncKey::decode(&key).map_err(js_err)?;
        Ok(serde_json::json!({"url": k.url}).to_string())
    }

    /// Checks a repeat the way saving the task would (a valid rule, a date, no deadline) without saving anything.
    /// `when_json` is a `When` or `null`; `deadline` is `YYYY-MM-DD` or absent. Throws the core's error.
    #[wasm_bindgen(js_name = checkRepeat)]
    pub fn check_repeat(rule_json: String, when_json: String, deadline: Option<String>) -> Res<()> {
        let rule: prio_core::RepeatRule = parse("repeat rule", &rule_json)?;
        let when: Option<prio_core::When> = parse("date", &when_json)?;
        let deadline = deadline.as_deref().map(today).transpose()?;
        prio_core::repeat::check_schedule(&rule, when.as_ref(), deadline).map_err(js_err)
    }

    /// The reminder policy: `{fire_now, timers}` for `list` (reminders) at `now_ms`,
    /// skipping the keys in `shown` (key to fire time in ms).
    #[wasm_bindgen(js_name = planReminders)]
    pub fn plan_reminders(list_json: String, now_ms: f64, shown_json: String) -> Res<String> {
        let list: Vec<prio_core::Reminder> = parse("reminders", &list_json)?;
        let shown: std::collections::HashMap<String, i64> = parse("shown keys", &shown_json)?;
        to_json(&reminders::plan(&list, instant(now_ms)?, &shown))
    }

    /// Drops shown keys whose fire time is more than 48 hours old.
    #[wasm_bindgen(js_name = pruneShown)]
    pub fn prune_shown(shown_json: String, now_ms: f64) -> Res<String> {
        let shown: std::collections::HashMap<String, i64> = parse("shown keys", &shown_json)?;
        to_json(&reminders::prune_shown(shown, instant(now_ms)?))
    }

    /// The key identifying one showing of a reminder.
    #[wasm_bindgen(js_name = reminderKey)]
    pub fn reminder_key(reminder_json: String) -> Res<String> {
        let r: prio_core::Reminder = parse("reminder", &reminder_json)?;
        Ok(reminders::reminder_key(&r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::*;

    wasm_bindgen_test_configure!(run_in_browser);

    #[wasm_bindgen_test]
    fn error_bodies_carry_the_codes_the_worker_matches() {
        let code = |e: PrioError| error_body(&e)["code"].as_str().map(str::to_string);
        let other = PrioError::HistoryMismatch(prio_core::rejoin::OTHER_TASKS.into());
        assert_eq!(code(other).as_deref(), Some("other_tasks"));
        let none = PrioError::InvalidInput(prio_core::rejoin::NO_TASKS.into());
        assert_eq!(code(none).as_deref(), Some("no_tasks"));
        let choose = PrioError::InvalidInput(prio_core::engine::CHOOSE_JOIN.into());
        assert_eq!(code(choose).as_deref(), Some("choose_join"));
        let account = PrioError::Account {
            status: 403,
            code: "account_disabled".into(),
            message: "disabled".into(),
        };
        assert_eq!(code(account).as_deref(), Some("account_disabled"));
        assert_eq!(code(PrioError::HistoryMismatch("gone".into())), None);
        assert_eq!(code(PrioError::InvalidInput("other".into())), None);
    }
}
