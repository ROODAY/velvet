//! Browser wrapper over velvet-core. Everything crosses the boundary as JSON
//! strings in the core's serde shapes; errors are thrown as `JsError` whose
//! message is `{"kind": ..., "message": ...}`.
#![cfg(target_arch = "wasm32")]

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use futures::StreamExt;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use velvet_core::engine::{Command, CommandOutput, Engine, EngineConfig};
use velvet_core::join::JoinMode;
use velvet_core::reminders;
use velvet_core::search::SearchQuery;
use velvet_core::sync::ServerUrl;
use velvet_core::views;
use velvet_core::{ListKey, NewTask, TaskId, VelvetError};
use wasm_bindgen::prelude::*;

mod account;
mod http;

type Res<T> = std::result::Result<T, JsError>;

fn synced(o: &velvet_core::sync::SyncOutcome) -> String {
    serde_json::json!({"changed": o.changed, "put_back": o.put_back, "left_out": o.left_out})
        .to_string()
}

fn js_err(e: VelvetError) -> JsError {
    JsError::new(&error_body(&e).to_string())
}

/// The `{"kind", "message"}` body of an error, plus a `code` the worker
/// tells refusals apart by: the server's on an `account` error (wrong
/// credentials, a disabled account, a non-Velvet answer), and `other_tasks`,
/// `no_tasks` or `choose_join` for the core's rejoin and join refusals.
fn error_body(e: &VelvetError) -> serde_json::Value {
    let mut body = serde_json::json!({"kind": e.kind(), "message": e.to_string()});
    let code = match e {
        VelvetError::Account { code, .. } => Some(code.as_str()),
        e if velvet_core::join::is_other_tasks(e) => Some("other_tasks"),
        e if velvet_core::join::is_no_tasks(e) => Some("no_tasks"),
        e if velvet_core::engine::is_choose_join(e) => Some("choose_join"),
        _ => None,
    };
    if let Some(code) = code {
        body["code"] = serde_json::Value::String(code.to_string());
    }
    body
}

fn invalid(msg: impl std::fmt::Display) -> JsError {
    js_err(VelvetError::InvalidInput(msg.to_string()))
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
    serde_json::to_string(v).map_err(|e| js_err(VelvetError::Corrupt(e.to_string())))
}

fn instant(ms: f64) -> Res<DateTime<Utc>> {
    if !ms.is_finite() {
        return Err(invalid("bad timestamp"));
    }
    DateTime::from_timestamp_millis(ms as i64).ok_or_else(|| invalid("timestamp out of range"))
}

#[wasm_bindgen]
pub struct VelvetWasm {
    engine: Engine,
    callback: Rc<RefCell<Option<js_sys::Function>>>,
    listening: Cell<bool>,
}

#[wasm_bindgen]
impl VelvetWasm {
    /// Opens (or creates) the IndexedDB database `db_name`; `tz` is an IANA name.
    pub async fn open(db_name: String, tz: String) -> Res<VelvetWasm> {
        let tz = tz
            .parse::<chrono_tz::Tz>()
            .map_err(|_| invalid(format!("unknown time zone {tz:?}")))?;
        let engine = Engine::open_indexeddb(&db_name, EngineConfig { tz })
            .await
            .map_err(js_err)?;
        Ok(VelvetWasm {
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

    /// An `AddTask` with the caller's task id: repeating it adds nothing.
    #[wasm_bindgen(js_name = addTaskAs)]
    pub async fn add_task_as(&self, id: String, task_json: String) -> Res<String> {
        let id = uuid::Uuid::parse_str(&id).map_err(|e| invalid(format!("bad task id: {e}")))?;
        let task: NewTask = parse("task", &task_json)?;
        let id = self
            .engine
            .add_task_as(TaskId(id), task)
            .await
            .map_err(js_err)?;
        to_json(&CommandOutput::Task(id))
    }

    pub fn lists(&self, today_str: String, now_ms: f64) -> Res<String> {
        to_json(&views::lists(
            &self.engine.snapshot(),
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    #[wasm_bindgen(js_name = listView)]
    pub fn list_view(&self, key_json: String, today_str: String, now_ms: f64) -> Res<String> {
        let key: ListKey = parse("list key", &key_json)?;
        let v = views::list_view(
            &self.engine.snapshot(),
            &key,
            today(&today_str)?,
            instant(now_ms)?,
        )
        .map_err(js_err)?;
        to_json(&v)
    }

    #[wasm_bindgen(js_name = allTasks)]
    pub fn all_tasks(&self, keys_json: String, today_str: String, now_ms: f64) -> Res<String> {
        let keys: Vec<ListKey> = parse("list keys", &keys_json)?;
        to_json(&views::all_tasks(
            &self.engine.snapshot(),
            &keys,
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    pub fn starred(&self, today_str: String, now_ms: f64) -> Res<String> {
        to_json(&views::starred_view(
            &self.engine.snapshot(),
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    /// A `StarredView`: Starred's sort, and its tasks with their headings.
    #[wasm_bindgen(js_name = starredView)]
    pub fn starred_sorted(&self, today_str: String, now_ms: f64) -> Res<String> {
        to_json(&views::starred(
            &self.engine.snapshot(),
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    /// A `SearchResult` for a `SearchQuery`.
    pub fn search(&self, query_json: String, today_str: String, now_ms: f64) -> Res<String> {
        let query: SearchQuery = parse("search", &query_json)?;
        to_json(&velvet_core::search::search(
            &self.engine.snapshot(),
            &query,
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    /// Every tag on an open or completed task: a `TagSummary` list.
    pub fn tags(&self) -> Res<String> {
        to_json(&views::tags(&self.engine.snapshot()))
    }

    /// The priorities of the user's own on open and completed tasks: a list of strings.
    #[wasm_bindgen(js_name = ownPriorities)]
    pub fn own_priorities(&self) -> Res<String> {
        to_json(&views::own_priorities(&self.engine.snapshot()))
    }

    /// An `AgendaView`: every open task with a date or deadline, by day.
    pub fn agenda(&self, today_str: String, now_ms: f64) -> Res<String> {
        to_json(&velvet_core::agenda::agenda(
            &self.engine.snapshot(),
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    /// A `TaskItem` or `null`.
    pub fn task(&self, id: String, today_str: String, now_ms: f64) -> Res<String> {
        let id: TaskId = parse("task id", &to_json(&id)?)?;
        to_json(&views::task(
            &self.engine.snapshot(),
            id,
            today(&today_str)?,
            instant(now_ms)?,
        ))
    }

    /// When the views next change within the day (ms), if they do.
    #[wasm_bindgen(js_name = nextChange)]
    pub fn next_change(&self, now_ms: f64) -> Res<Option<f64>> {
        Ok(
            views::next_change(&self.engine.snapshot(), instant(now_ms)?)
                .map(|t| t.timestamp_millis() as f64),
        )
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

    /// Syncs through the session in `cfg_json` (`{server, token, client_id,
    /// key, key_format}`), of the account this device last synced with;
    /// returns `{"changed": bool, "put_back": n, "left_out": n}`.
    #[wasm_bindgen(js_name = syncSession)]
    pub async fn sync_session(&self, cfg_json: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let out = self.engine.sync_own(c.sync).await.map_err(js_err)?;
        Ok(synced(&out))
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

    /// Whether this device had the account under `client_id`, now or before its
    /// key was replaced. `last_client_id`: of the account last synced with.
    #[wasm_bindgen(js_name = knowsAccount)]
    pub async fn knows_account(
        &self,
        client_id: String,
        last_client_id: Option<String>,
    ) -> Res<bool> {
        let id = last_client(Some(client_id))?.unwrap_or_default();
        let last = last_client(last_client_id)?;
        self.engine.knows_account(id, last).await.map_err(js_err)
    }

    /// `join` through a session; `mode` also takes "Rejoin". Returns
    /// `{"changed": bool, "put_back": n, "left_out": n}`.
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
        Ok(synced(&out))
    }

    /// Combines this device with the account's new history
    /// (after a key rotation): `{"changed": bool, "applied": n, "left_out": n}`.
    pub async fn rejoin(&self, cfg_json: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let out = self.engine.rejoin(c.sync).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed, "applied": out.put_back, "left_out": out.left_out}).to_string())
    }

    /// `uploadToServer` through a session: `{"changed": bool}`.
    #[wasm_bindgen(js_name = uploadSession)]
    pub async fn upload_session(&self, cfg_json: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let out = self.engine.upload_to_server(c.sync).await.map_err(js_err)?;
        Ok(serde_json::json!({"changed": out.changed}).to_string())
    }

    /// Starts a key rotation and uploads the account's tasks under a new key
    /// (velvet-core's `rotation::prepare`): `{"pending": PendingKey,
    /// "dropped_earlier": bool}`. Keep `pending` until `rotateCommit` says
    /// what happened.
    #[wasm_bindgen(js_name = rotatePrepare)]
    pub async fn rotate_prepare(&self, cfg_json: String, password: String) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let api = account::api(&c.server);
        let p = velvet_core::rotation::prepare(&self.engine, &api, &c.session, &password, &c.sync)
            .await
            .map_err(|e| js_err(e.error))?;
        let pending = serde_json::to_value(&p.pending)
            .map_err(|e| js_err(VelvetError::Corrupt(e.to_string())))?;
        Ok(
            serde_json::json!({"pending": pending, "dropped_earlier": p.dropped_earlier})
                .to_string(),
        )
    }

    /// Puts the account back under this device's key (velvet-core's
    /// `rotation::put_back`): `{"client_id": uuid, "key_format": n}`.
    #[wasm_bindgen(js_name = putBack)]
    pub async fn put_back(
        &self,
        cfg_json: String,
        password: String,
        current: String,
    ) -> Res<String> {
        let c = account::session_config(&cfg_json)?;
        let api = account::api(&c.server);
        let current = last_client(Some(current))?.unwrap_or_default();
        let (id, format) = velvet_core::rotation::put_back(
            &self.engine,
            &api,
            &c.session,
            &password,
            &c.sync,
            current,
        )
        .await
        .map_err(js_err)?;
        Ok(
            serde_json::json!({"client_id": id, "key_format": account::format_number(format)})
                .to_string(),
        )
    }

    /// Empties this device's storage (unsynced changes included).
    pub async fn clear(&self) -> Res<()> {
        self.engine.clear().await.map_err(js_err)
    }

    /// Whether this replica holds a live task or list (the cross-account
    /// question's "has local data"; the CLI's `has_local_data`).
    #[wasm_bindgen(js_name = hasLocalData)]
    pub fn has_local_data(&self) -> bool {
        let idx = self.engine.snapshot();
        idx.tasks
            .values()
            .any(|t| t.status != velvet_core::TaskStatus::Deleted)
            || idx.lists.values().any(|l| !l.deleted)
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

    /// Checks a repeat the way saving the task would (a valid rule, a date, no deadline) without saving anything.
    /// `when_json` is a `When` or `null`; `deadline` is `YYYY-MM-DD` or absent. Throws the core's error.
    #[wasm_bindgen(js_name = checkRepeat)]
    pub fn check_repeat(rule_json: String, when_json: String, deadline: Option<String>) -> Res<()> {
        let rule: velvet_core::RepeatRule = parse("repeat rule", &rule_json)?;
        let when: Option<velvet_core::When> = parse("date", &when_json)?;
        let deadline = deadline.as_deref().map(today).transpose()?;
        velvet_core::repeat::check_schedule(&rule, when.as_ref(), deadline).map_err(js_err)
    }

    /// Checks the name of a new tag, and returns the name to store: without the
    /// spaces around it and a `#` in front. Throws the core's error.
    #[wasm_bindgen(js_name = checkTag)]
    pub fn check_tag(name: String) -> Res<String> {
        velvet_core::tags::check_tag(&name).map_err(js_err)
    }

    /// The reminder policy: `{fire_now, timers}` for `list` (reminders) at `now_ms`,
    /// skipping the keys in `shown` (key to fire time in ms).
    #[wasm_bindgen(js_name = planReminders)]
    pub fn plan_reminders(list_json: String, now_ms: f64, shown_json: String) -> Res<String> {
        let list: Vec<velvet_core::Reminder> = parse("reminders", &list_json)?;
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
        let r: velvet_core::Reminder = parse("reminder", &reminder_json)?;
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
        let code = |e: VelvetError| error_body(&e)["code"].as_str().map(str::to_string);
        let other = VelvetError::HistoryMismatch(velvet_core::join::OTHER_TASKS.into());
        assert_eq!(code(other).as_deref(), Some("other_tasks"));
        let none = VelvetError::InvalidInput(velvet_core::join::NO_TASKS.into());
        assert_eq!(code(none).as_deref(), Some("no_tasks"));
        let choose = VelvetError::InvalidInput(velvet_core::engine::CHOOSE_JOIN.into());
        assert_eq!(code(choose).as_deref(), Some("choose_join"));
        let account = VelvetError::Account {
            status: 403,
            code: "account_disabled".into(),
            message: "disabled".into(),
        };
        assert_eq!(code(account).as_deref(), Some("account_disabled"));
        assert_eq!(code(VelvetError::HistoryMismatch("gone".into())), None);
        assert_eq!(code(VelvetError::InvalidInput("other".into())), None);
    }
}
