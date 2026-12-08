//! Sync configuration, the shareable sync key, and error mapping.

use crate::error::{PrioError, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const PREFIX: &str = "prio1:";

#[derive(Clone, PartialEq)]
pub struct SyncConfig {
    pub url: String,
    pub client_id: Uuid,
    pub secret: Vec<u8>,
    pub avoid_snapshots: bool,
}

impl std::fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncConfig")
            .field("url", &self.url)
            .field("client_id", &self.client_id)
            .field("secret", &"<redacted>")
            .field("avoid_snapshots", &self.avoid_snapshots)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncOutcome {
    /// Whether the synced data differs from what was there before.
    pub changed: bool,
    /// Whether this device had changes of its own and they reached the
    /// server. Joins report `false`: they say only whether data changed.
    pub sent: bool,
}

/// Everything needed to pair a device: server, client id and encryption secret.
#[derive(Clone, PartialEq)]
pub struct SyncKey {
    pub url: String,
    pub client_id: Uuid,
    pub secret: [u8; 32],
}

impl std::fmt::Debug for SyncKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncKey")
            .field("url", &self.url)
            .field("client_id", &self.client_id)
            .field("secret", &"<redacted>")
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct Wire {
    u: String,
    c: Uuid,
    s: String,
}

fn bad(msg: &str) -> PrioError {
    PrioError::InvalidInput(format!("invalid sync key: {msg}"))
}

impl SyncKey {
    /// A new key with a random client id and a secret from the OS CSPRNG
    /// (`crypto.getRandomValues` in the browser).
    pub fn generate(url: &str) -> SyncKey {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("operating system randomness is available");
        SyncKey {
            url: url.to_string(),
            client_id: Uuid::new_v4(),
            secret,
        }
    }

    pub fn encode(&self) -> String {
        let wire = Wire {
            u: self.url.clone(),
            c: self.client_id,
            s: B64.encode(self.secret),
        };
        let json = serde_json::to_vec(&wire).expect("sync key serializes");
        format!("{PREFIX}{}", B64.encode(json))
    }

    pub fn decode(s: &str) -> Result<SyncKey> {
        let body = s.trim().strip_prefix(PREFIX).ok_or_else(|| bad("prefix"))?;
        let json = B64.decode(body).map_err(|_| bad("not base64"))?;
        let wire: Wire = serde_json::from_slice(&json).map_err(|_| bad("not valid JSON"))?;
        if !(wire.u.starts_with("http://") || wire.u.starts_with("https://")) {
            return Err(bad("server URL must start with http:// or https://"));
        }
        let after_scheme = wire.u.split_once("://").map_or("", |(_, r)| r);
        let host = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        if host.is_empty() {
            return Err(bad("server URL has no host"));
        }
        let secret = B64.decode(&wire.s).map_err(|_| bad("secret not base64"))?;
        let secret: [u8; 32] = secret
            .try_into()
            .map_err(|_| bad("secret must be 32 bytes"))?;
        Ok(SyncKey {
            url: wire.u,
            client_id: wire.c,
            secret,
        })
    }

    pub fn config(&self, avoid_snapshots: bool) -> SyncConfig {
        SyncConfig {
            url: self.url.clone(),
            client_id: self.client_id,
            secret: self.secret.to_vec(),
            avoid_snapshots,
        }
    }
}

/// Maps a TaskChampion error from a sync call onto a typed error. The
/// message (including the anyhow cause chain) is kept in the result.
///
/// TaskChampion flattens HTTP failures into `Error::Server(String)` before we
/// see them, so the type is gone. We therefore match only on the fixed prefix
/// or suffix of those messages, never on text that can contain the user's URL
/// (`"<url> responded with <code> <reason>"`, `"error sending request ..."`).
pub(crate) fn map_sync_error(e: taskchampion::Error) -> PrioError {
    let msg = format!("{e:#}");
    match classify(&e) {
        Kind::Unreachable => PrioError::SyncUnreachable(msg),
        Kind::Rejected => PrioError::SyncRejected(msg),
        Kind::Invalid => PrioError::InvalidInput(msg),
        Kind::Other => PrioError::Storage(msg),
    }
}

enum Kind {
    Unreachable,
    Rejected,
    Invalid,
    Other,
}

fn classify(e: &taskchampion::Error) -> Kind {
    use taskchampion::Error;
    match e {
        // `OutOfSync` means the server's version chain lost this replica's
        // base, which a retry does not fix. The join rebuild is what
        // avoids it when switching accounts.
        Error::OutOfSync | Error::ServerUnimplemented => Kind::Rejected,
        Error::Server(s) => {
            if s.starts_with("Could not parse ") {
                Kind::Invalid
            } else if let Some(code) = http_status(s) {
                match code {
                    401 | 403 => Kind::Rejected,
                    404 | 429 | 500..=599 => Kind::Unreachable,
                    _ => Kind::Other,
                }
            } else if s.starts_with("error sending request") {
                // Connection, DNS, TLS or timeout failure.
                Kind::Unreachable
            } else {
                Kind::Other
            }
        }
        Error::Other(a) => {
            // `Replica::sync` wraps the underlying error with context, so look
            // for a TaskChampion error inside the chain first.
            if let Some(inner) = a
                .chain()
                .find_map(|c| c.downcast_ref::<taskchampion::Error>())
            {
                return classify(inner);
            }
            // Wrong secret: authenticated decryption fails. Look only at the
            // innermost cause, which is TaskChampion's fixed message.
            let root = a.chain().last().map(|c| c.to_string()).unwrap_or_default();
            if root.starts_with("error while unsealing") {
                Kind::Rejected
            } else {
                Kind::Other
            }
        }
        _ => Kind::Other,
    }
}

/// The status code of `"<url> responded with <code> <reason>"`.
fn http_status(s: &str) -> Option<u16> {
    let (_, tail) = s.rsplit_once(" responded with ")?;
    tail.split(' ').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_key_roundtrip_and_rejects() {
        let k = SyncKey::generate("https://sync.example.com");
        let s = k.encode();
        assert!(s.starts_with("prio1:"));
        assert_eq!(SyncKey::decode(&s).unwrap(), k);
        assert_ne!(SyncKey::generate("x").secret, k.secret);
        let cfg = k.config(true);
        assert_eq!(cfg.url, k.url);
        assert_eq!(cfg.client_id, k.client_id);
        assert_eq!(cfg.secret, k.secret.to_vec());
        assert!(cfg.avoid_snapshots);

        let bad = |s: &str| matches!(SyncKey::decode(s), Err(PrioError::InvalidInput(_)));
        assert!(bad(&s.replace("prio1:", "prio2:")));
        assert!(bad("prio1:!!!not base64!!!"));
        assert!(bad("prio1:bm90IGpzb24")); // "not json"
        // Wrong secret length.
        let short = format!(
            r#"{{"u":"http://x","c":"{}","s":"{}"}}"#,
            uuid::Uuid::new_v4(),
            B64.encode([1u8; 31])
        );
        assert!(bad(&format!("prio1:{}", B64.encode(short))));
    }

    #[test]
    fn debug_redacts_secret() {
        let k = SyncKey {
            url: "http://x".into(),
            client_id: Uuid::nil(),
            secret: [200u8; 32],
        };
        let mut out = vec![format!("{k:?}"), format!("{:?}", k.config(false))];
        out.push(format!("{:#?}", k.config(true)));
        for d in out {
            assert!(!d.contains(&B64.encode(k.secret)), "{d}");
            assert!(!d.contains("200"), "{d}");
            assert!(d.contains("<redacted>"), "{d}");
        }
    }

    #[test]
    fn decode_validates_url() {
        let enc = |url: &str| {
            let mut k = SyncKey::generate("http://ok");
            k.url = url.into();
            k.encode()
        };
        assert!(SyncKey::decode(&enc("https://a.b")).is_ok());
        assert!(SyncKey::decode(&enc("http://a.b")).is_ok());
        for bad in ["", "ftp://a", "example.com", "javascript:x"] {
            assert!(
                matches!(SyncKey::decode(&enc(bad)), Err(PrioError::InvalidInput(_))),
                "{bad}"
            );
        }
    }

    fn srv(s: &str) -> taskchampion::Error {
        taskchampion::Error::Server(s.to_string())
    }

    #[test]
    fn maps_connection_failures_to_unreachable() {
        for e in [
            srv("error sending request for url (http://127.0.0.1:9/v1/x)"),
            // The user's URL mentions "encrypted" and "401": still just unreachable.
            srv("error sending request for url (http://encrypted.example/ (401))"),
            srv("http://h/ responded with 503 Service Unavailable"),
        ] {
            assert!(
                matches!(map_sync_error(e), PrioError::SyncUnreachable(_)),
                "should be unreachable"
            );
        }
    }

    #[test]
    fn maps_through_anyhow_context() {
        use anyhow::Context;
        let wrap = |e: taskchampion::Error| {
            taskchampion::Error::Other(
                Err::<(), _>(e)
                    .context("Failed to synchronize with server")
                    .unwrap_err(),
            )
        };
        let e = wrap(srv("error sending request for url (http://x/)"));
        assert!(matches!(map_sync_error(e), PrioError::SyncUnreachable(_)));
        let e = wrap(srv("http://x/ responded with 403 Forbidden"));
        assert!(matches!(map_sync_error(e), PrioError::SyncRejected(_)));
    }

    #[test]
    fn maps_401_and_403_to_rejected() {
        for e in [
            srv("http://h/v1/x responded with 401 Unauthorized"),
            srv("http://h/v1/x responded with 403 Forbidden"),
        ] {
            let m = map_sync_error(e);
            assert!(matches!(&m, PrioError::SyncRejected(s) if s.contains("responded with")));
        }
    }

    #[test]
    fn maps_decrypt_failure_to_rejected_and_ignores_url_text() {
        use anyhow::Context;
        let root = anyhow::anyhow!("error while unsealing encrypted value: Unspecified");
        let e = taskchampion::Error::Other(
            Err::<(), _>(root)
                .context("Failed to synchronize with server")
                .unwrap_err(),
        );
        assert!(matches!(map_sync_error(e), PrioError::SyncRejected(_)));
        // A URL that merely contains the words must not be rejected.
        let e = srv("Could not parse http://encrypted/unsealing as a URL");
        assert!(matches!(map_sync_error(e), PrioError::InvalidInput(_)));
        let e = taskchampion::Error::Other(anyhow::anyhow!("disk full at /encrypted/unsealing"));
        assert!(matches!(map_sync_error(e), PrioError::Storage(_)));
    }

    #[test]
    fn decode_rejects_url_without_host() {
        let enc = |url: &str| {
            let mut k = SyncKey::generate("http://ok");
            k.url = url.into();
            k.encode()
        };
        for url in ["http://", "https:///x", "http://?q", "https://#f"] {
            let r = SyncKey::decode(&enc(url));
            assert!(
                matches!(&r, Err(PrioError::InvalidInput(m)) if m.starts_with("invalid sync key: ")),
                "{url}: {r:?}"
            );
        }
        assert!(SyncKey::decode(&enc("http://h/x?y#z")).is_ok());
    }

    #[test]
    fn status_404_and_429_are_unreachable() {
        for e in [
            srv("http://h/v1/x responded with 404 Not Found"),
            srv("http://h/v1/x responded with 429 Too Many Requests"),
        ] {
            assert!(matches!(map_sync_error(e), PrioError::SyncUnreachable(_)));
        }
    }
}
