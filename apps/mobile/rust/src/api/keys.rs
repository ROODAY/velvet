//! Sync keys and servers. A key is a secret: nothing here returns or logs it.

use super::engine::on_own_thread;
use super::types::*;
use prio_core::sync::{ServerUrl, SyncKey};

/// A new key for the sync server at `url` (the server it is created on; it
/// fills the server field when the key is pasted elsewhere).
#[flutter_rust_bridge::frb(sync)]
pub fn generate_key(url: String) -> String {
    SyncKey::generate(&url).encode()
}

/// Validates `key` and returns its server URL only.
#[flutter_rust_bridge::frb(sync)]
pub fn check_key(key: String) -> BridgeResult<KeyInfoDto> {
    let k = SyncKey::decode(&key)?;
    Ok(KeyInfoDto { url: k.url })
}

/// The account's client id (uuid); store it as the last-synced account.
#[flutter_rust_bridge::frb(sync)]
pub fn key_client_id(key: String) -> BridgeResult<String> {
    Ok(SyncKey::decode(&key)?.client_id.to_string())
}

/// The canonical form of a server URL (trimmed, no trailing slash), or
/// `invalid_input` with the reason.
#[flutter_rust_bridge::frb(sync)]
pub fn normalize_server(url: String) -> BridgeResult<String> {
    Ok(ServerUrl::parse(&url)?.as_str().to_string())
}

/// What `server` holds for the account `client_id` (uuid), without its
/// secret. Uploads nothing.
pub async fn probe_server(server: String, client_id: String) -> BridgeResult<ServerProbeDto> {
    let server = ServerUrl::parse(&server)?;
    let id = parse_uuid(&client_id)?;
    on_own_thread(move || async move { Ok(prio_core::sync::probe(&server, id).await.into()) }).await
}

/// The server's new address when `server` answers with a move redirect to a
/// server that has the account's data; `None` otherwise, including when the
/// server can't be reached (it hasn't said it moved). Callers that count a
/// check as done must clear that when the sync that follows fails.
pub async fn check_moved(server: String, client_id: String) -> BridgeResult<Option<String>> {
    let server = ServerUrl::parse(&server)?;
    let id = parse_uuid(&client_id)?;
    on_own_thread(move || async move {
        Ok(prio_core::sync::check_moved(&server, id)
            .await?
            .map(|u| u.as_str().to_string()))
    })
    .await
}

/// [`check_moved`] for a session: the server's new address (normalized)
/// when the session's server answers with a move to a server that has the
/// account's data; `None` otherwise, including when it can't be reached.
pub async fn check_moved_session(cfg: SessionConfigDto) -> BridgeResult<Option<String>> {
    let c = super::account::session_config(cfg)?;
    on_own_thread(move || async move {
        Ok(
            prio_core::sync::check_moved_session(&c.server, &c.session, c.sync.client_id)
                .await?
                .map(|u| u.as_str().to_string()),
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    #[test]
    fn check_key_hides_secret() {
        let k = SyncKey::generate("https://sync.example.test");
        let secret_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(k.secret);
        let secret_std = base64::engine::general_purpose::STANDARD.encode(k.secret);
        let info = check_key(k.encode()).unwrap();
        let shown = format!("{info:?}");
        for needle in [&secret_b64, &secret_std] {
            assert!(!shown.contains(needle.as_str()), "secret leaked into Debug");
            assert!(
                !info.url.contains(needle.as_str()),
                "secret leaked into url"
            );
        }
        assert_eq!(info.url, "https://sync.example.test");
        assert_eq!(key_client_id(k.encode()).unwrap(), k.client_id.to_string());
        assert_eq!(
            check_key("garbage".into()).unwrap_err().kind,
            "invalid_input"
        );
    }

    #[test]
    fn normalize_server_trims_and_rejects() {
        assert_eq!(
            normalize_server("  https://tasks.example.com/sync/ ".into()).unwrap(),
            "https://tasks.example.com/sync"
        );
        for bad in [
            "",
            "tasks.example.com",
            "ftp://tasks.example.com",
            "https://",
        ] {
            assert_eq!(
                normalize_server(bad.into()).unwrap_err().kind,
                "invalid_input",
                "{bad}"
            );
        }
    }

    #[tokio::test]
    async fn probe_and_move_check_reject_bad_input() {
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            probe_server("nope".into(), id.clone())
                .await
                .unwrap_err()
                .kind,
            "invalid_input"
        );
        assert_eq!(
            probe_server("http://127.0.0.1:9".into(), "x".into())
                .await
                .unwrap_err()
                .kind,
            "invalid_input"
        );
        assert_eq!(
            check_moved("nope".into(), id).await.unwrap_err().kind,
            "invalid_input"
        );
    }

    #[tokio::test]
    async fn probe_closed_port_is_unreachable() {
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            probe_server("http://127.0.0.1:9".into(), id).await.unwrap(),
            ServerProbeDto::Unreachable
        );
    }

    #[tokio::test]
    async fn check_moved_follows_a_move_to_a_server_with_data() {
        let Some(new) = prio_core::test_support::spawn_prio_server(false) else {
            return;
        };
        // An account with data on the new server (key format 1, plain route).
        let k = prio_core::test_support::Account::legacy(&new)
            .await
            .legacy_key();
        let dir = tempfile::tempdir().unwrap();
        let e = prio_core::engine::Engine::open_sqlite(
            dir.path().to_path_buf(),
            prio_core::engine::EngineConfig { tz: chrono_tz::UTC },
        )
        .await
        .unwrap();
        e.sync(k.config(&ServerUrl::parse(&new.url).unwrap(), true))
            .await
            .unwrap();
        let old = prio_core::test_support::redirect_server(&new.url);
        let id = k.client_id.to_string();
        assert_eq!(
            check_moved(old, id.clone()).await.unwrap().as_deref(),
            Some(new.url.trim_end_matches('/'))
        );
        // No redirect: no move.
        assert_eq!(check_moved(new.url.clone(), id).await.unwrap(), None);
    }
}
