//! The account API, key forms, pairing codes and the strength meter, plus
//! the session config every session op takes. Errors come from the core's
//! `VelvetError` and carry no token, key, password or pairing code.

use super::engine::on_own_thread;
use super::types::*;
use velvet_core::account::{AccountApi, ReqwestHttp, TokenExpiry};
use velvet_core::key::{EncryptionKey, KeyFormat, parse_raw};
use velvet_core::pairing::PairCode;
use velvet_core::sync::{ServerUrl, Session, SyncConfig, session_url};

/// A [`SessionConfigDto`], checked. Rust only.
#[flutter_rust_bridge::frb(ignore)]
pub(crate) struct SessionConfig {
    pub server: ServerUrl,
    pub session: Session,
    pub sync: SyncConfig,
}

/// Checks `c`. The error names no value: only which field is wrong.
pub(crate) fn session_config(c: SessionConfigDto) -> BridgeResult<SessionConfig> {
    let server = ServerUrl::parse(&c.server)?;
    let session = Session::new(c.token)?;
    let client_id = uuid::Uuid::parse_str(&c.client_id)
        .map_err(|_| invalid("bad session config: the client id isn't a uuid"))?;
    let key = parse_raw(&c.key)?;
    let format = KeyFormat::from_u8(c.key_format)?;
    // Phones avoid snapshots.
    let sync = SyncConfig::session(&server, &session, client_id, &key, format, true);
    Ok(SessionConfig {
        server,
        session,
        sync,
    })
}

pub(crate) fn api(server: &ServerUrl) -> BridgeResult<AccountApi<ReqwestHttp>> {
    Ok(AccountApi::new(server.clone(), ReqwestHttp::new()?))
}

fn server_api(server: &str) -> BridgeResult<AccountApi<ReqwestHttp>> {
    api(&ServerUrl::parse(server)?)
}

fn session(token: String) -> BridgeResult<Session> {
    Ok(Session::new(token)?)
}

/// `GET info` of the server at `server`.
pub async fn account_info(server: String) -> BridgeResult<ServerInfoDto> {
    let api = server_api(&server)?;
    on_own_thread(move || async move { Ok(api.info().await?.into()) }).await
}

/// A new account and this device's session on it.
pub async fn signup(
    server: String,
    email: String,
    password: String,
    device_name: String,
    invite: Option<String>,
) -> BridgeResult<SignedInDto> {
    let api = server_api(&server)?;
    on_own_thread(move || async move {
        Ok(api
            .signup(&email, &password, &device_name, invite.as_deref())
            .await?
            .into())
    })
    .await
}

pub async fn login(
    server: String,
    email: String,
    password: String,
    device_name: String,
) -> BridgeResult<SignedInDto> {
    let api = server_api(&server)?;
    on_own_thread(
        move || async move { Ok(api.login(&email, &password, &device_name).await?.into()) },
    )
    .await
}

/// A session from a pairing code's grant.
pub async fn redeem(
    server: String,
    grant: String,
    device_name: String,
) -> BridgeResult<SignedInDto> {
    let api = server_api(&server)?;
    on_own_thread(move || async move { Ok(api.redeem(&grant, &device_name).await?.into()) }).await
}

/// Revokes the session `token`.
pub async fn logout(server: String, token: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.logout(&s).await?) }).await
}

pub async fn me(server: String, token: String) -> BridgeResult<MeDto> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.me(&s).await?.into()) }).await
}

/// The account's sessions: devices and agent tokens.
pub async fn sessions(server: String, token: String) -> BridgeResult<Vec<SessionInfoDto>> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move {
        Ok(api
            .sessions(&s)
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    })
    .await
}

pub async fn revoke_session(server: String, token: String, id: i64) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.revoke(&s, id).await?) }).await
}

/// Registers this session for UnifiedPush pushes at `endpoint`, encrypted to
/// the subscription keys (`p256dh`, `auth`: base64url).
pub async fn push_register(
    server: String,
    token: String,
    endpoint: String,
    p256dh: String,
    auth: String,
) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(
        move || async move { Ok(api.push_register(&s, &endpoint, &p256dh, &auth).await?) },
    )
    .await
}

/// Removes this session's push registration.
pub async fn push_unregister(server: String, token: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.push_unregister(&s).await?) }).await
}

/// A new agent token with `scopes`, shown once.
pub async fn create_token(
    server: String,
    token: String,
    name: String,
    scopes: Vec<String>,
    expiry: TokenExpiryDto,
) -> BridgeResult<NewTokenDto> {
    let api = server_api(&server)?;
    let s = session(token)?;
    let expiry = match expiry {
        TokenExpiryDto::Never => TokenExpiry::Never,
        TokenExpiryDto::Days(d) => TokenExpiry::Days(d),
        TokenExpiryDto::Through { date, tz } => {
            TokenExpiry::through_date(&date, &parse_tz(&tz)?, chrono::Utc::now())?
        }
    };
    on_own_thread(move || async move {
        let t = api.create_token(&s, &name, &scopes, expiry).await?;
        Ok(NewTokenDto {
            token: t.token.as_str().to_string(),
            id: t.id,
        })
    })
    .await
}

/// Changes the password and signs out the sessions in `revoke`.
pub async fn change_password(
    server: String,
    token: String,
    current: String,
    new: String,
    revoke: Vec<i64>,
) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(
        move || async move { Ok(api.change_password(&s, &current, &new, &revoke).await?) },
    )
    .await
}

/// Fails with `account` and the code `wrong_password` for a wrong password.
pub async fn check_password(server: String, token: String, password: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.check_password(&s, &password).await?) }).await
}

pub async fn verify_resend(server: String, token: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.verify_resend(&s).await?) }).await
}

pub async fn reset_request(server: String, email: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    on_own_thread(move || async move { Ok(api.reset_request(&email).await?) }).await
}

/// A single-use pairing grant for setting up another device.
pub async fn pair(server: String, token: String) -> BridgeResult<GrantDto> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.pair(&s).await?.into()) }).await
}

/// Drops a pending rotation.
pub async fn rotate_abort(server: String, token: String, password: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.rotate_abort(&s, &password).await?) }).await
}

/// Commits the rotation `pending` (from `rotate_prepare`).
pub async fn rotate_commit(
    server: String,
    token: String,
    password: String,
    pending: PendingKeyDto,
) -> BridgeResult<CommittedDto> {
    let api = server_api(&server)?;
    let s = session(token)?;
    let pending = velvet_core::rotation::PendingKey::try_from(pending)?;
    on_own_thread(move || async move {
        Ok(velvet_core::rotation::commit(&api, &s, &password, &pending)
            .await
            .into())
    })
    .await
}

pub async fn delete_account(server: String, token: String, password: String) -> BridgeResult<()> {
    let api = server_api(&server)?;
    let s = session(token)?;
    on_own_thread(move || async move { Ok(api.delete_account(&s, &password).await?) }).await
}

/// A new encryption key: the 43-character raw form.
#[flutter_rust_bridge::frb(sync)]
pub fn new_key() -> String {
    EncryptionKey::generate().to_raw()
}

/// The 24 words of the raw key `raw`.
#[flutter_rust_bridge::frb(sync)]
pub fn key_words(raw: String) -> BridgeResult<String> {
    Ok(parse_raw(&raw)?.to_words())
}

/// A key typed or pasted: 24 words or the raw key.
#[flutter_rust_bridge::frb(sync)]
pub fn parse_key(text: String) -> BridgeResult<ParsedKeyDto> {
    let p = velvet_core::key::parse_key(&text)?;
    Ok(ParsedKeyDto {
        key: p.key.to_raw(),
    })
}

/// A `velvettasks://pair` code.
#[flutter_rust_bridge::frb(sync)]
pub fn parse_pair_code(text: String) -> BridgeResult<PairCodeDto> {
    Ok(match PairCode::parse(&text)? {
        PairCode::Pair { server, grant, key } => PairCodeDto::Pair {
            server: server.as_str().to_string(),
            grant,
            key: key.to_raw(),
        },
    })
}

/// A `velvettasks://pair` code for `grant` and the raw key `key`.
#[flutter_rust_bridge::frb(sync)]
pub fn pair_link(server: String, grant: String, key: String) -> BridgeResult<String> {
    let server = ServerUrl::parse(&server)?;
    let key = parse_raw(&key)?;
    Ok(PairCode::pair_link(&server, &grant, &key))
}

/// Taskwarrior's settings for the agent token `token` and the raw key `key`.
#[flutter_rust_bridge::frb(sync)]
pub fn taskwarrior_settings(
    server: String,
    token: String,
    client_id: String,
    key: String,
) -> BridgeResult<TaskwarriorSettingsDto> {
    let server = ServerUrl::parse(&server)?;
    let key = parse_raw(&key)?;
    Ok(velvet_core::taskwarrior::settings(&server, &session(token)?, &client_id, &key).into())
}

/// How guessable `password` is; `inputs` are words it shouldn't lean on
/// (the email and its local part).
#[flutter_rust_bridge::frb(sync)]
pub fn strength(password: String, inputs: Vec<String>) -> StrengthDto {
    let inputs: Vec<&str> = inputs.iter().map(String::as_str).collect();
    velvet_core::strength::check(&password, &inputs).into()
}

/// What the server holds for the session's account, through the session.
pub async fn probe_session(cfg: SessionConfigDto) -> BridgeResult<ServerProbeDto> {
    let c = session_config(cfg)?;
    on_own_thread(move || async move {
        let url = session_url(&c.server, &c.session);
        Ok(velvet_core::sync::probe(&url, c.sync.client_id)
            .await
            .into())
    })
    .await
}

/// Whether the config's key opens the account's data; `wrong_key` if not.
pub async fn check_session_key(cfg: SessionConfigDto) -> BridgeResult<KeyFoundDto> {
    let c = session_config(cfg)?;
    on_own_thread(move || async move { Ok(velvet_core::sync::check_key(&c.sync).await?.into()) })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SessionConfigDto {
        SessionConfigDto {
            server: "https://tasks.example.test/sync".into(),
            token: "T".repeat(43),
            client_id: uuid::Uuid::new_v4().to_string(),
            key: new_key(),
            key_format: 2,
        }
    }

    #[test]
    fn parse_key_forms() {
        let raw = new_key();
        let words = key_words(raw.clone()).unwrap();
        // Capitals, commas and a newline.
        let messy: String = words
            .split(' ')
            .enumerate()
            .map(|(i, w)| match i {
                3 => format!("{},", w.to_uppercase()),
                11 => format!("{w}\n"),
                _ => format!("{w} "),
            })
            .collect();
        assert_eq!(parse_key(messy).unwrap().key, raw);
        // Raw with a trailing `=`.
        assert_eq!(
            parse_key(format!("{raw}=")).unwrap(),
            ParsedKeyDto { key: raw.clone() }
        );
        // A pairing code is refused with the core's message.
        let code = pair_link("https://tasks.example.test".into(), "g".into(), raw).unwrap();
        let e = parse_key(code).unwrap_err();
        assert_eq!(e.kind, "invalid_input");
        assert!(e.message.contains("this is a pairing code"), "{e}");
    }

    #[test]
    fn pair_code_round_trip() {
        let raw = new_key();
        let link = pair_link(
            "https://tasks.example.test/sync/".into(),
            "grant_abc".into(),
            raw.clone(),
        )
        .unwrap();
        let want = PairCodeDto::Pair {
            server: "https://tasks.example.test/sync".into(),
            grant: "grant_abc".into(),
            key: raw.clone(),
        };
        assert_eq!(parse_pair_code(link.clone()).unwrap(), want);
        let upper = link.replacen("velvettasks://pair", "VELVETTASKS://PAIR", 1);
        assert_eq!(parse_pair_code(upper).unwrap(), want);
        // Any other kind of link is an invalid code.
        let join = "velvettasks://join?server=https%3A%2F%2Fold.example.test&key=x".to_string();
        let e = parse_pair_code(join).unwrap_err();
        assert_eq!(e.kind, "invalid_input");
        assert_eq!(e.message, "invalid pairing code: unknown kind of link");
        assert_eq!(
            parse_pair_code("nope".into()).unwrap_err().kind,
            "invalid_input"
        );
    }

    #[test]
    fn taskwarrior_settings_are_the_cores() {
        let key = new_key();
        let token = "t0kAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
        let s = taskwarrior_settings(
            "https://x.test/sync".into(),
            token.into(),
            "c1".into(),
            key.clone(),
        )
        .unwrap();
        assert_eq!(
            s,
            TaskwarriorSettingsDto {
                server_url: format!("https://x.test/sync/s/{token}/"),
                client_id: "c1".into(),
                encryption_secret: key.clone(),
            }
        );
        let dbg = format!("{s:?}");
        assert!(!dbg.contains(token) && !dbg.contains(&key), "{dbg}");
        let e = taskwarrior_settings(
            "https://x.test/sync".into(),
            "short".into(),
            "c1".into(),
            key,
        )
        .unwrap_err();
        assert_eq!(e.kind, "invalid_input");
    }

    #[test]
    fn strength_scores() {
        let s = strength("password1".into(), vec![]);
        assert!(s.score < 3, "{s:?}");
        assert!(s.warning.is_some(), "{s:?}");
        assert!(strength("vX9#qL2!mZ7$wR4@tK8%".into(), vec![]).score >= 3);
    }

    #[test]
    fn dtos_redact_secrets() {
        let c = cfg();
        let shown = format!("{c:?}");
        assert!(
            !shown.contains(&c.token) && !shown.contains(&c.key),
            "{shown}"
        );
        let s = SignedInDto {
            token: c.token.clone(),
            uid: None,
            client_id: c.client_id.clone(),
            key_format: 2,
        };
        assert!(!format!("{s:?}").contains(&c.token));
        let g = GrantDto {
            grant: "grant-secret-xyz".into(),
            expires_ms: 1,
        };
        assert!(!format!("{g:?}").contains("grant-secret-xyz"));
        let p = PendingKeyDto {
            client_id: c.client_id.clone(),
            old_client_id: c.client_id.clone(),
            key: c.key.clone(),
        };
        assert!(!format!("{p:?}").contains(&c.key));
        let t = NewTokenDto {
            token: c.token.clone(),
            id: 1,
        };
        assert!(!format!("{t:?}").contains(&c.token));
        let code = parse_pair_code(
            pair_link(c.server.clone(), "grant-secret-xyz".into(), c.key.clone()).unwrap(),
        )
        .unwrap();
        let shown = format!("{code:?}");
        assert!(!shown.contains("grant-secret-xyz") && !shown.contains(&c.key));
        let parsed = parse_key(c.key.clone()).unwrap();
        assert!(!format!("{parsed:?}").contains(&c.key));
        // A pending key converts to the core's and back.
        let core: velvet_core::rotation::PendingKey = p.clone().try_into().unwrap();
        assert_eq!(PendingKeyDto::from(core), p);
        // Only the raw form: a pending key is never typed in.
        let words = PendingKeyDto {
            key: key_words(c.key.clone()).unwrap(),
            ..p.clone()
        };
        let refused: BridgeResult<velvet_core::rotation::PendingKey> = words.try_into();
        assert_eq!(refused.unwrap_err().kind, "invalid_input");
    }

    #[test]
    fn bad_session_config_names_no_value() {
        let cases = [
            SessionConfigDto {
                server: "nope-server".into(),
                ..cfg()
            },
            SessionConfigDto {
                token: "short-token-value".into(),
                ..cfg()
            },
            SessionConfigDto {
                client_id: "not-a-uuid-value".into(),
                ..cfg()
            },
            SessionConfigDto {
                key: "not-a-key-value".into(),
                ..cfg()
            },
            SessionConfigDto {
                key_format: 9,
                ..cfg()
            },
        ];
        for c in cases {
            let shown = format!("{c:?}");
            let Err(e) = session_config(c.clone()) else {
                panic!("accepted {shown}");
            };
            assert_eq!(e.kind, "invalid_input", "{shown}");
            for value in [&c.server, &c.token, &c.client_id, &c.key] {
                assert!(!e.message.contains(value.as_str()), "{e} names {shown}");
            }
        }
        // And through a bridge function.
        let bad_token = futures::executor::block_on(me(
            "https://tasks.example.test".into(),
            "short-token-value".into(),
        ))
        .unwrap_err();
        assert_eq!(bad_token.kind, "invalid_input");
        assert!(!bad_token.message.contains("short-token-value"));
    }
}
