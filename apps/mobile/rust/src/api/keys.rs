//! Sync servers. Nothing here returns or logs a key or a token.

use super::engine::on_own_thread;
use super::types::*;
use velvet_core::sync::ServerUrl;

/// The canonical form of a server URL (trimmed, no trailing slash), or
/// `invalid_input` with the reason.
#[flutter_rust_bridge::frb(sync)]
pub fn normalize_server(url: String) -> BridgeResult<String> {
    Ok(ServerUrl::parse(&url)?.as_str().to_string())
}

/// The server's new address (normalized) when the session's server answers
/// with a move redirect to a server that has the account's data; `None`
/// otherwise, including when it can't be reached (it hasn't said it moved).
/// Callers that count a check as done must clear that when the sync that
/// follows fails.
pub async fn check_moved_session(cfg: SessionConfigDto) -> BridgeResult<Option<String>> {
    let c = super::account::session_config(cfg)?;
    on_own_thread(move || async move {
        Ok(
            velvet_core::sync::check_moved_session(&c.server, &c.session, c.sync.client_id)
                .await?
                .map(|u| u.as_str().to_string()),
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn cfg_of(server: &str, a: &velvet_core::test_support::Account) -> SessionConfigDto {
        SessionConfigDto {
            server: server.to_string(),
            token: a.session.as_str().to_string(),
            client_id: a.client_id.to_string(),
            key: a.key.to_raw(),
            key_format: a.format as u8,
        }
    }

    #[tokio::test]
    async fn move_check_rejects_a_bad_config() {
        let cfg = SessionConfigDto {
            server: "nope".into(),
            token: "t".repeat(43),
            client_id: uuid::Uuid::new_v4().to_string(),
            key: velvet_core::key::EncryptionKey::generate().to_raw(),
            key_format: 2,
        };
        assert_eq!(
            check_moved_session(cfg).await.unwrap_err().kind,
            "invalid_input"
        );
    }

    #[tokio::test]
    async fn check_moved_session_follows_a_move_to_a_server_with_data() {
        let Some(new) = velvet_core::test_support::spawn_velvet_server() else {
            return;
        };
        // An account with data on the new server, through its session.
        let a = velvet_core::test_support::Account::new(&new).await;
        let dir = tempfile::tempdir().unwrap();
        let e = velvet_core::engine::Engine::open_sqlite(
            dir.path().to_path_buf(),
            velvet_core::engine::EngineConfig { tz: chrono_tz::UTC },
        )
        .await
        .unwrap();
        e.exec(velvet_core::engine::Command::AddTask(
            velvet_core::NewTask {
                list: velvet_core::ListKey::MyTasks,
                parent: None,
                title: "moved".into(),
                details: String::new(),
                when: None,
                deadline: None,
                starred: false,
                repeat: None,
                nag: None,
                priority: None,
                tags: vec![],
            },
        ))
        .await
        .unwrap();
        e.sync(a.config(true)).await.unwrap();
        let old = velvet_core::test_support::redirect_server(&new.url);
        assert_eq!(
            check_moved_session(cfg_of(&old, &a))
                .await
                .unwrap()
                .as_deref(),
            Some(new.url.trim_end_matches('/'))
        );
        // No redirect: no move.
        assert_eq!(
            check_moved_session(cfg_of(&new.url, &a)).await.unwrap(),
            None
        );
    }
}
