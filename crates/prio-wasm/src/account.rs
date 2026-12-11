//! The account API, key forms, pairing codes and the strength meter: static
//! functions of [`PrioWasm`], plus the session config every session binding
//! takes. JSON strings in and out; errors are `{"kind", "message"}`, and no
//! message carries a token, a key, a password or a pairing code.

use crate::http::FetchHttp;
use crate::{PrioWasm, Res, error_body, invalid, js_err, parse, to_json};
use prio_core::PrioError;
use prio_core::account::{AccountApi, SignedIn, TokenExpiry};
use prio_core::key::{EncryptionKey, KeyFormat, parse_key, parse_raw};
use prio_core::pairing::PairCode;
use prio_core::rotation::{self, Committed, PendingKey};
use prio_core::sync::{KeyCheck, ServerUrl, Session, SyncConfig, SyncKey, session_url};
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::*;

/// A device session and the key it syncs with, as the worker stores them.
pub(crate) struct SessionConfig {
    pub server: ServerUrl,
    pub session: Session,
    pub sync: SyncConfig,
}

#[derive(Deserialize)]
struct SessionConfigJson {
    server: String,
    token: String,
    client_id: uuid::Uuid,
    key: String,
    key_format: u8,
}

/// `{"server", "token", "client_id", "key", "key_format"}`. The error names
/// no value: serde's would quote a bad one.
pub(crate) fn session_config(json: &str) -> Res<SessionConfig> {
    let c: SessionConfigJson = serde_json::from_str(json).map_err(|_| {
        invalid(
            "bad session config: expected server, token, client_id, key and key_format (1 or 2)",
        )
    })?;
    let server = ServerUrl::parse(&c.server).map_err(js_err)?;
    let session = Session::new(c.token).map_err(js_err)?;
    let key = parse_raw(&c.key).map_err(js_err)?;
    let format = KeyFormat::from_u8(c.key_format).map_err(js_err)?;
    let sync = SyncConfig::session(&server, &session, c.client_id, &key, format, false);
    Ok(SessionConfig {
        server,
        session,
        sync,
    })
}

pub(crate) fn api(server: &ServerUrl) -> AccountApi<FetchHttp> {
    AccountApi::new(server.clone(), FetchHttp)
}

fn server_api(server: &str) -> Res<AccountApi<FetchHttp>> {
    Ok(api(&ServerUrl::parse(server).map_err(js_err)?))
}

fn session(token: String) -> Res<Session> {
    Session::new(token).map_err(js_err)
}

fn format_number(f: KeyFormat) -> u8 {
    f as u8
}

fn signed_in(s: SignedIn) -> String {
    json!({
        "token": s.session.as_str(),
        "client_id": s.client_id,
        "key_format": format_number(s.key_format),
    })
    .to_string()
}

/// `"never"`, `{"days": n}` or `{"at_ms": n}`.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ExpiryJson {
    Never,
    #[serde(untagged)]
    Days {
        days: u32,
    },
    #[serde(untagged)]
    At {
        at_ms: i64,
    },
    /// The last day the token works, in `tz` (IANA): `TokenExpiry::through_date`.
    #[serde(untagged)]
    Through {
        date: String,
        tz: String,
    },
}

fn session_id(id: f64) -> Res<i64> {
    if id.is_finite() && id.fract() == 0.0 && id.abs() < 9_007_199_254_740_992.0 {
        Ok(id as i64)
    } else {
        Err(invalid("bad session id"))
    }
}

#[wasm_bindgen]
impl PrioWasm {
    /// `ServerInfo` of the server at `server`.
    #[wasm_bindgen(js_name = accountInfo)]
    pub async fn account_info(server: String) -> Res<String> {
        to_json(&server_api(&server)?.info().await.map_err(js_err)?)
    }

    /// `{token, client_id, key_format}` of a new account's device session.
    pub async fn signup(
        server: String,
        email: String,
        password: String,
        device_name: String,
        invite: Option<String>,
    ) -> Res<String> {
        let api = server_api(&server)?;
        let s = api
            .signup(&email, &password, &device_name, invite.as_deref())
            .await
            .map_err(js_err)?;
        Ok(signed_in(s))
    }

    /// `{token, client_id, key_format}`.
    pub async fn login(
        server: String,
        email: String,
        password: String,
        device_name: String,
    ) -> Res<String> {
        let api = server_api(&server)?;
        let s = api
            .login(&email, &password, &device_name)
            .await
            .map_err(js_err)?;
        Ok(signed_in(s))
    }

    /// `{token, client_id, key_format}` from a pairing code's grant.
    pub async fn redeem(server: String, grant: String, device_name: String) -> Res<String> {
        let api = server_api(&server)?;
        let s = api.redeem(&grant, &device_name).await.map_err(js_err)?;
        Ok(signed_in(s))
    }

    /// Revokes the session `token`.
    pub async fn logout(server: String, token: String) -> Res<()> {
        server_api(&server)?
            .logout(&session(token)?)
            .await
            .map_err(js_err)
    }

    /// `Me`.
    pub async fn me(server: String, token: String) -> Res<String> {
        to_json(
            &server_api(&server)?
                .me(&session(token)?)
                .await
                .map_err(js_err)?,
        )
    }

    /// `SessionInfo[]`.
    pub async fn sessions(server: String, token: String) -> Res<String> {
        to_json(
            &server_api(&server)?
                .sessions(&session(token)?)
                .await
                .map_err(js_err)?,
        )
    }

    #[wasm_bindgen(js_name = revokeSession)]
    pub async fn revoke_session(server: String, token: String, id: f64) -> Res<()> {
        let id = session_id(id)?;
        server_api(&server)?
            .revoke(&session(token)?, id)
            .await
            .map_err(js_err)
    }

    /// `{token, id}` of a new agent token. `scopes_json` is a string array;
    /// `expiry_json` is `"never"`, `{"days": 30|90}`, `{"at_ms": n}` or
    /// `{"date": "YYYY-MM-DD", "tz": "<IANA zone>"}` (the last day it works).
    #[wasm_bindgen(js_name = createToken)]
    pub async fn create_token(
        server: String,
        token: String,
        name: String,
        scopes_json: String,
        expiry_json: String,
    ) -> Res<String> {
        let scopes: Vec<String> = parse("scopes", &scopes_json)?;
        let expiry = match parse::<ExpiryJson>("expiry", &expiry_json)? {
            ExpiryJson::Never => TokenExpiry::Never,
            ExpiryJson::Days { days } => TokenExpiry::Days(days),
            ExpiryJson::At { at_ms } => TokenExpiry::At(at_ms),
            ExpiryJson::Through { date, tz } => {
                let tz = tz
                    .parse::<chrono_tz::Tz>()
                    .map_err(|_| invalid(format!("unknown time zone {tz:?}")))?;
                // The page's clock (chrono's needs a feature this crate doesn't turn on).
                let now = chrono::DateTime::from_timestamp_millis(js_sys::Date::now() as i64)
                    .ok_or_else(|| invalid("the clock is out of range"))?;
                TokenExpiry::through_date(&date, &tz, now).map_err(js_err)?
            }
        };
        let t = server_api(&server)?
            .create_token(&session(token)?, &name, &scopes, expiry)
            .await
            .map_err(js_err)?;
        Ok(json!({"token": t.token.as_str(), "id": t.id}).to_string())
    }

    /// `revoke_json` is an array of session ids to sign out.
    #[wasm_bindgen(js_name = changePassword)]
    pub async fn change_password(
        server: String,
        token: String,
        current: String,
        next: String,
        revoke_json: String,
    ) -> Res<()> {
        let revoke: Vec<i64> = parse("session ids", &revoke_json)?;
        server_api(&server)?
            .change_password(&session(token)?, &current, &next, &revoke)
            .await
            .map_err(js_err)
    }

    /// Throws `account` with the code `wrong_password` for a wrong password.
    #[wasm_bindgen(js_name = checkPassword)]
    pub async fn check_password(server: String, token: String, password: String) -> Res<()> {
        server_api(&server)?
            .check_password(&session(token)?, &password)
            .await
            .map_err(js_err)
    }

    /// The new setting.
    #[wasm_bindgen(js_name = setTaskwarrior)]
    pub async fn set_taskwarrior(server: String, token: String, on: bool) -> Res<bool> {
        server_api(&server)?
            .set_taskwarrior(&session(token)?, on)
            .await
            .map_err(js_err)
    }

    #[wasm_bindgen(js_name = verifyEmail)]
    pub async fn verify_email(server: String, link_token: String) -> Res<()> {
        server_api(&server)?
            .verify(&link_token)
            .await
            .map_err(js_err)
    }

    #[wasm_bindgen(js_name = verifyResend)]
    pub async fn verify_resend(server: String, token: String) -> Res<()> {
        server_api(&server)?
            .verify_resend(&session(token)?)
            .await
            .map_err(js_err)
    }

    #[wasm_bindgen(js_name = resetRequest)]
    pub async fn reset_request(server: String, email: String) -> Res<()> {
        server_api(&server)?
            .reset_request(&email)
            .await
            .map_err(js_err)
    }

    #[wasm_bindgen(js_name = resetConfirm)]
    pub async fn reset_confirm(server: String, link_token: String, password: String) -> Res<()> {
        server_api(&server)?
            .reset_confirm(&link_token, &password)
            .await
            .map_err(js_err)
    }

    /// `{grant, expires_ms}`: a single-use pairing code.
    pub async fn pair(server: String, token: String) -> Res<String> {
        to_json(
            &server_api(&server)?
                .pair(&session(token)?)
                .await
                .map_err(js_err)?,
        )
    }

    /// Commits the rotation `pending_json` (from `rotatePrepare`):
    /// `{"outcome": "done", "key_format": n}`, or `"dropped"` (the old key
    /// stays) or `"unknown"` (keep the pending key) with `"error"`.
    #[wasm_bindgen(js_name = rotateCommit)]
    pub async fn rotate_commit(
        server: String,
        token: String,
        password: String,
        pending_json: String,
    ) -> Res<String> {
        let pending: PendingKey = serde_json::from_str(&pending_json)
            .map_err(|_| invalid("bad pending key: expected client_id, old_client_id and key"))?;
        let api = server_api(&server)?;
        let out = match rotation::commit(&api, &session(token)?, &password, &pending).await {
            Committed::Done(f) => json!({"outcome": "done", "key_format": format_number(f)}),
            Committed::Dropped(e) => json!({"outcome": "dropped", "error": error_body(&e)}),
            Committed::Unknown(e) => json!({"outcome": "unknown", "error": error_body(&e)}),
        };
        Ok(out.to_string())
    }

    /// Drops a pending rotation.
    #[wasm_bindgen(js_name = rotateAbort)]
    pub async fn rotate_abort(server: String, token: String, password: String) -> Res<()> {
        server_api(&server)?
            .rotate_abort(&session(token)?, &password)
            .await
            .map_err(js_err)
    }

    #[wasm_bindgen(js_name = deleteAccount)]
    pub async fn delete_account(server: String, token: String, password: String) -> Res<()> {
        server_api(&server)?
            .delete_account(&session(token)?, &password)
            .await
            .map_err(js_err)
    }

    /// A new encryption key: the 43-character raw form.
    #[wasm_bindgen(js_name = newKey)]
    pub fn new_key() -> String {
        EncryptionKey::generate().to_raw()
    }

    /// The 24 words of the raw key `raw`.
    #[wasm_bindgen(js_name = keyWords)]
    pub fn key_words(raw: String) -> Res<String> {
        Ok(parse_raw(&raw).map_err(js_err)?.to_words())
    }

    /// `{key: raw, legacy_client_id: uuid | null, legacy_server: url | null}`
    /// from 24 words, the raw key or a `prio1:` key (whose client id and
    /// normalized server the `legacy_` fields are).
    #[wasm_bindgen(js_name = parseKey)]
    pub fn parse_key(text: String) -> Res<String> {
        let p = parse_key(&text).map_err(js_err)?;
        let server = p
            .legacy_client_id
            .and_then(|_| SyncKey::decode(&text).ok())
            .and_then(|k| ServerUrl::parse(&k.url).ok())
            .map(|s| s.as_str().to_string());
        Ok(json!({
            "key": p.key.to_raw(),
            "legacy_client_id": p.legacy_client_id,
            "legacy_server": server,
        })
        .to_string())
    }

    /// `{"kind": "pair", server, grant, key}` or
    /// `{"kind": "join", server | null, key, client_id}` (a legacy link).
    #[wasm_bindgen(js_name = parsePairCode)]
    pub fn parse_pair_code(text: String) -> Res<String> {
        let v = match PairCode::parse(&text).map_err(js_err)? {
            PairCode::Pair { server, grant, key } => json!({
                "kind": "pair", "server": server.as_str(), "grant": grant, "key": key.to_raw(),
            }),
            PairCode::LegacyJoin { server, key } => {
                // The same 32 bytes in the raw form.
                let raw = parse_key(&key.encode()).map_err(js_err)?.key.to_raw();
                json!({
                    "kind": "join",
                    "server": server.as_ref().map(|s| s.as_str()),
                    "key": raw,
                    "client_id": key.client_id,
                })
            }
        };
        Ok(v.to_string())
    }

    /// A `prio://pair` code for `grant` and the raw key `key`.
    #[wasm_bindgen(js_name = pairLink)]
    pub fn pair_link(server: String, grant: String, key: String) -> Res<String> {
        let server = ServerUrl::parse(&server).map_err(js_err)?;
        let key = parse_raw(&key).map_err(js_err)?;
        Ok(PairCode::pair_link(&server, &grant, &key))
    }

    /// `Strength` of `password`; `inputs_json` is a string array of words it
    /// shouldn't lean on (the email and its local part).
    pub fn strength(password: String, inputs_json: String) -> Res<String> {
        let inputs: Vec<String> = parse("strength inputs", &inputs_json)?;
        let inputs: Vec<&str> = inputs.iter().map(String::as_str).collect();
        to_json(&prio_core::strength::check(&password, &inputs))
    }

    /// What the server holds for the session's account, through the session:
    /// a `ServerProbe` string.
    #[wasm_bindgen(js_name = probeSession)]
    pub async fn probe_session(cfg_json: String) -> Res<String> {
        let c = session_config(&cfg_json)?;
        let url = session_url(&c.server, &c.session);
        let p = prio_core::sync::probe(&url, c.sync.client_id).await;
        match serde_json::to_value(p) {
            Ok(serde_json::Value::String(s)) => Ok(s),
            _ => Err(js_err(PrioError::Corrupt("bad probe".into()))),
        }
    }

    /// Whether the session config's key opens the account's data:
    /// `"unlocks"` or `"no_data"`; throws `wrong_key`.
    #[wasm_bindgen(js_name = checkSessionKey)]
    pub async fn check_session_key(cfg_json: String) -> Res<String> {
        let c = session_config(&cfg_json)?;
        let out = match prio_core::sync::check_key(&c.sync).await.map_err(js_err)? {
            KeyCheck::Unlocks => "unlocks",
            KeyCheck::NoData => "no_data",
        };
        Ok(out.to_string())
    }
}
