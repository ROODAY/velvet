//! Sync configuration, the shareable sync key, and error mapping.

use crate::error::{PrioError, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const PREFIX: &str = "prio1:";

#[derive(Debug, Clone, PartialEq)]
pub struct SyncConfig {
    pub url: String,
    pub client_id: Uuid,
    pub secret: Vec<u8>,
    pub avoid_snapshots: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncOutcome {
    /// Whether the synced data differs from what was there before.
    pub changed: bool,
}

/// Everything needed to pair a device: server, client id and encryption secret.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncKey {
    pub url: String,
    pub client_id: Uuid,
    pub secret: [u8; 32],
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
    /// A new key with a random client id and secret (random v4 uuids come
    /// from the OS CSPRNG, also on wasm32).
    pub fn generate(url: &str) -> SyncKey {
        let mut secret = [0u8; 32];
        secret[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        secret[16..].copy_from_slice(Uuid::new_v4().as_bytes());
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
pub(crate) fn map_sync_error(e: taskchampion::Error) -> PrioError {
    use taskchampion::Error;
    let msg = format!("{e:#}");
    match e {
        Error::OutOfSync | Error::ServerUnimplemented => PrioError::SyncRejected(msg),
        Error::Database(_) | Error::Usage(_) => PrioError::Storage(msg),
        Error::Server(_) | Error::Other(_) => {
            // Wrong secret: the server's data fails to decrypt.
            if msg.contains("unsealing") || msg.contains("encrypted") {
                return PrioError::SyncRejected(msg);
            }
            // reqwest: "HTTP status client error (401 Unauthorized) for url ..."
            if msg.contains("(401") || msg.contains("(403") {
                return PrioError::SyncRejected(msg);
            }
            if msg.contains("Could not parse") {
                return PrioError::InvalidInput(msg);
            }
            // Connection, DNS, TLS, timeout, or the server failing (5xx).
            if msg.contains("error sending request") || msg.contains("HTTP status server error") {
                return PrioError::SyncUnreachable(msg);
            }
            PrioError::Storage(msg)
        }
        _ => PrioError::Storage(msg),
    }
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
}
