//! Tokens, password hashes and email addresses.
//!
//! Tokens (session, invite, email, pairing) are 32 random bytes from
//! `ring`'s `SystemRandom`, base64url without padding (43 characters). The
//! database stores only their SHA-256, in hex. Never log a token.

use anyhow::anyhow;
use argon2::{Algorithm, Argon2, Params, PasswordHasher, PasswordVerifier, Version};
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};

use crate::config::Limits;

/// Longest password accepted, in bytes.
pub const MAX_PASSWORD_BYTES: usize = 1024;

/// Longest address a new account can have, in bytes (the most SMTP can
/// deliver to).
pub const MAX_EMAIL_BYTES: usize = 254;

/// A fresh random token: 32 bytes, base64url without padding.
pub fn new_token() -> String {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("the system's random number generator failed");
    base64url(&bytes)
}

/// What the database stores for a token: its SHA-256, in lowercase hex.
pub fn hash_token(token: &str) -> String {
    let d = digest(&SHA256, token.as_bytes());
    let mut hex = String::with_capacity(64);
    for b in d.as_ref() {
        hex.push(char::from(HEX[usize::from(b >> 4)]));
        hex.push(char::from(HEX[usize::from(b & 0xf)]));
    }
    hex
}

const HEX: &[u8; 16] = b"0123456789abcdef";
const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(crate) fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        // 1 byte → 2 characters, 2 → 3, 3 → 4 (no padding).
        for i in 0..=chunk.len() {
            out.push(char::from(B64URL[(n >> (18 - 6 * i) & 0x3f) as usize]));
        }
    }
    out
}

/// Decodes base64url without padding. `None` for padding, the standard
/// alphabet's `+` and `/`, any other character, or an impossible length.
pub(crate) fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for &c in chunk {
            let v = B64URL.iter().position(|&x| x == c)?;
            n = n << 6 | v as u32;
        }
        // Left-align the sextets in 24 bits.
        n <<= 6 * (4 - chunk.len());
        let take = chunk.len() * 6 / 8;
        for i in 0..take {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    // Reject non-canonical encodings (nonzero trailing bits).
    if base64url(&out) != s {
        return None;
    }
    Some(out)
}

/// A device or token name, trimmed: 1 to 100 characters, else
/// `400 name_invalid`.
pub(super) fn check_name(name: &str) -> Result<String, super::api::ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(super::api::ApiError::new(
            axum::http::StatusCode::BAD_REQUEST,
            "name_invalid",
        ));
    }
    Ok(name.to_string())
}

/// An Argon2id PHC string for `password`, with the cost in `limits`.
pub fn hash_password(password: &str, limits: &Limits) -> anyhow::Result<String> {
    let params = Params::new(limits.argon2_m_kib, limits.argon2_t, limits.argon2_p, None)
        .map_err(|e| anyhow!("Argon2 parameters: {e}"))?;
    let hash = Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(password.as_bytes())
        .map_err(|e| anyhow!("hashing the password failed: {e}"))?;
    Ok(hash.to_string())
}

/// Whether `password` matches the PHC string `phc`. The cost is read from
/// `phc`, so raising the configured cost never breaks stored passwords.
pub fn verify_password(password: &str, phc: &str) -> bool {
    Argon2::default()
        .verify_password(password.as_bytes(), phc)
        .is_ok()
}

/// A PHC string with the cost in `limits` that no password matches, for
/// verifying against when there is no account: the verification costs what
/// a real one does, so timing doesn't tell whether the account exists.
/// (Fixed salt, all-zero hash; nothing to hash at start-up.)
pub fn dummy_hash(limits: &Limits) -> String {
    format!(
        "$argon2id$v=19$m={},t={},p={}$c29tZXNhbHRzb21lc2FsdA${}",
        limits.argon2_m_kib,
        limits.argon2_t,
        limits.argon2_p,
        "A".repeat(43)
    )
}

/// At least `min` characters, at most [`MAX_PASSWORD_BYTES`] bytes; no
/// composition rules.
pub fn check_password_rules(password: &str, min: usize) -> Result<(), &'static str> {
    if password.len() > MAX_PASSWORD_BYTES {
        Err("password_too_long")
    } else if password.chars().count() < min {
        Err("password_too_short")
    } else {
        Ok(())
    }
}

/// `" Ana@Example.COM "` → `"ana@example.com"`. `"email_invalid"` unless it
/// has exactly one `@`, something on both sides and no whitespace.
pub fn normalize_email(email: &str) -> Result<String, &'static str> {
    let email = email.trim().to_lowercase();
    match email.split_once('@') {
        Some((local, domain))
            if !local.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && !email.contains(char::is_whitespace) =>
        {
            Ok(email)
        }
        _ => Err("email_invalid"),
    }
}

/// [`normalize_email`] for a new account: also `"email_invalid"` past
/// [`MAX_EMAIL_BYTES`]. Lookups don't use it, so an older account with a
/// longer address keeps working.
pub fn normalize_new_email(email: &str) -> Result<String, &'static str> {
    normalize_email(email).and_then(|email| {
        if email.len() > MAX_EMAIL_BYTES {
            return Err("email_invalid");
        }
        Ok(email)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_43_chars_and_distinct() {
        let a = new_token();
        let b = new_token();
        assert_eq!(a.len(), 43);
        assert_eq!(b.len(), 43);
        assert_ne!(a, b);
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
        let h = hash_token(&a);
        assert_eq!(h.len(), 64);
        assert_eq!(h, hash_token(&a));
        assert_ne!(h, hash_token(&b));
    }

    #[test]
    fn base64url_decode_round_trips_and_rejects_bad_input() {
        for len in 0..40usize {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 250) as u8).collect();
            assert_eq!(base64url_decode(&base64url(&data)), Some(data));
        }
        assert_eq!(base64url_decode("-_8"), Some(vec![0xfb, 0xff]));
        for bad in [
            "a", "ab=", "ab==", "a+b/", "a b!", "ab\n", "é", "AAAAA", "AB",
        ] {
            assert_eq!(base64url_decode(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn token_hash_is_sha256_hex() {
        assert_eq!(
            hash_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn password_roundtrip_and_wrong_password() {
        let phc = hash_password("correct horse", &Limits::default()).unwrap();
        assert!(phc.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"), "{phc}");
        assert!(verify_password("correct horse", &phc));
        assert!(!verify_password("x", &phc));
        assert!(!verify_password("correct horse", "not a hash"));
        // Two hashes of one password differ (random salt).
        assert_ne!(
            phc,
            hash_password("correct horse", &Limits::default()).unwrap()
        );
    }

    #[test]
    fn verification_reads_the_stored_parameters() {
        let raised = Limits {
            argon2_m_kib: 19456 * 2,
            argon2_t: 3,
            ..Limits::default()
        };
        let old = hash_password("pw", &Limits::default()).unwrap();
        let new = hash_password("pw", &raised).unwrap();
        assert!(new.starts_with("$argon2id$v=19$m=38912,t=3,p=1$"), "{new}");
        assert!(verify_password("pw", &old));
        assert!(verify_password("pw", &new));
    }

    #[test]
    fn the_dummy_hash_runs_a_full_verification_and_never_matches() {
        let limits = Limits {
            argon2_t: 3,
            ..Limits::default()
        };
        let dummy = dummy_hash(&limits);
        assert!(
            dummy.starts_with("$argon2id$v=19$m=19456,t=3,p=1$"),
            "{dummy}"
        );
        // A mismatch, not a parse error: the hash was computed.
        let res = Argon2::default().verify_password(b"correct horse", dummy.as_str());
        assert!(
            matches!(res, Err(argon2::password_hash::Error::PasswordInvalid)),
            "{res:?}"
        );
        assert!(!verify_password("", &dummy));
    }

    #[test]
    fn password_rules() {
        assert_eq!(
            check_password_rules("1234567", 8),
            Err("password_too_short")
        );
        assert_eq!(check_password_rules("12345678", 8), Ok(()));
        assert_eq!(check_password_rules("aaaaaaaa", 8), Ok(()));
        // Characters, not bytes: eight 2-byte characters are long enough.
        assert_eq!(check_password_rules("éééééééé", 8), Ok(()));
        assert_eq!(
            check_password_rules("123456789", 10),
            Err("password_too_short")
        );
        assert_eq!(check_password_rules(&"a".repeat(1024), 8), Ok(()));
        assert_eq!(
            check_password_rules(&"a".repeat(1025), 8),
            Err("password_too_long")
        );
    }

    #[test]
    fn emails_are_case_folded_and_trimmed() {
        assert_eq!(
            normalize_email(" Ana@Example.COM ").unwrap(),
            "ana@example.com"
        );
        assert_eq!(
            normalize_email("ana@example.com").unwrap(),
            "ana@example.com"
        );
        for bad in [
            "",
            "ana",
            "@example.com",
            "ana@",
            "a@b@c",
            "an a@example.com",
            " @ ",
        ] {
            assert_eq!(normalize_email(bad), Err("email_invalid"), "{bad:?}");
        }
    }
}
