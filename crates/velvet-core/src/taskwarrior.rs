//! Taskwarrior's sync settings for an agent token, built in one place so the
//! CLI, the web and Android show the same lines.

use crate::key::EncryptionKey;
use crate::sync::{ServerUrl, Session, session_url};
use serde::Serialize;

/// The name a Taskwarrior token gets.
pub const TOKEN_NAME: &str = "Taskwarrior";

/// Taskwarrior's three sync settings for one agent token.
#[derive(Clone, Serialize)] // Debug redacts token and secret
pub struct TaskwarriorSettings {
    pub server_url: String,
    pub client_id: String,
    pub encryption_secret: String,
}

impl std::fmt::Debug for TaskwarriorSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskwarriorSettings")
            .field("server_url", &crate::sync::redact(&self.server_url))
            .field("client_id", &self.client_id)
            .field("encryption_secret", &"<redacted>")
            .finish()
    }
}

/// The settings for `token`: the session's URL with a trailing `/` and the
/// key's 43-character form, which Taskwarrior 3 sends as the secret's bytes
/// (key format 2, see [`KeyFormat::Raw`](crate::key::KeyFormat::Raw)).
pub fn settings(
    server: &ServerUrl,
    token: &Session,
    client_id: &str,
    key: &EncryptionKey,
) -> TaskwarriorSettings {
    // Without the trailing `/`, Taskwarrior 3.4 drops the token segment and
    // syncs with `<server>/s/v1/client/…`.
    TaskwarriorSettings {
        server_url: format!("{}/", session_url(server, token).as_str()),
        client_id: client_id.to_string(),
        encryption_secret: key.to_raw(),
    }
}

impl TaskwarriorSettings {
    /// The three `name=value` lines for `.taskrc`, each ending in `\n`.
    pub fn taskrc(&self) -> String {
        format!(
            "sync.server.url={}\nsync.server.client_id={}\nsync.encryption_secret={}\n",
            self.server_url, self.client_id, self.encryption_secret
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Session tokens are 43 base64url characters.
    const TOKEN: &str = "t0kAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn sample() -> (TaskwarriorSettings, EncryptionKey) {
        let key = crate::key::parse_key(&format!("{} vote", ["zoo"; 23].join(" ")))
            .unwrap()
            .key;
        let s = settings(
            &ServerUrl::parse("https://x.test/sync").unwrap(),
            &Session::new(TOKEN.into()).unwrap(),
            "c1",
            &key,
        );
        (s, key)
    }

    #[test]
    fn settings_use_the_session_url_and_raw_key() {
        let (s, key) = sample();
        assert_eq!(
            s.taskrc(),
            format!(
                "sync.server.url=https://x.test/sync/s/{TOKEN}/\nsync.server.client_id=c1\nsync.encryption_secret={}\n",
                key.to_raw()
            )
        );
        assert_eq!(s.encryption_secret.len(), 43);
    }

    #[test]
    fn debug_redacts() {
        let (s, key) = sample();
        let dbg = format!("{s:?}");
        assert!(!dbg.contains("t0k"), "{dbg}");
        assert!(!dbg.contains(TOKEN), "{dbg}");
        assert!(!dbg.contains(&key.to_raw()), "{dbg}");
        assert!(dbg.contains("c1"), "{dbg}");
    }
}
