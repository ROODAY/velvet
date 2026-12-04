//! Sync keys. A key is a secret: nothing here returns or logs it.

use super::types::*;
use prio_core::sync::SyncKey;

/// A new key for the sync server at `url`.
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
}
