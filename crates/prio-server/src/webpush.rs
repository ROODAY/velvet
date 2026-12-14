//! Web Push primitives: message encryption (RFC 8291, `aes128gcm` content
//! coding of RFC 8188) and VAPID (RFC 8292) JWTs, on `ring` alone.

use std::fmt;

use ring::rand::SystemRandom;
use ring::{aead, agreement, hkdf, rand::SecureRandom, signature};

use crate::accounts::secret::{base64url, base64url_decode};

/// Record size announced in the RFC 8188 header. One record only, so the
/// plaintext plus delimiter and tag must fit; push payloads are tiny.
const RECORD_SIZE: u32 = 4096;

/// Why a key or an encryption failed. Never carries key material.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WebPushError {
    /// A key was malformed.
    BadKey,
    /// The crypto library failed.
    Crypto,
}

impl fmt::Display for WebPushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WebPushError::BadKey => "malformed push key",
            WebPushError::Crypto => "push encryption failed",
        })
    }
}

impl std::error::Error for WebPushError {}

/// The server's VAPID signing key (ECDSA P-256).
pub(crate) struct VapidKey {
    pkcs8: Vec<u8>,
    pair: signature::EcdsaKeyPair,
}

impl VapidKey {
    pub(crate) fn generate() -> VapidKey {
        let rng = SystemRandom::new();
        let doc = signature::EcdsaKeyPair::generate_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &rng,
        )
        .expect("the system's random number generator failed");
        VapidKey::from_pkcs8(doc.as_ref()).expect("ring made a key it cannot read")
    }

    pub(crate) fn from_pkcs8(der: &[u8]) -> Result<VapidKey, WebPushError> {
        let pair = signature::EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            der,
            &SystemRandom::new(),
        )
        .map_err(|_| WebPushError::BadKey)?;
        Ok(VapidKey {
            pkcs8: der.to_vec(),
            pair,
        })
    }

    pub(crate) fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }

    /// The public key as a 65-byte uncompressed point, base64url.
    pub(crate) fn public_key_b64(&self) -> String {
        use ring::signature::KeyPair;
        base64url(self.pair.public_key().as_ref())
    }

    /// An ES256 JWT for the push service at `aud` (its origin), expiring at
    /// `exp_unix`.
    pub(crate) fn jwt(&self, aud: &str, exp_unix: i64, sub: Option<&str>) -> String {
        let mut claims = serde_json::json!({ "aud": aud, "exp": exp_unix });
        if let Some(sub) = sub {
            claims["sub"] = sub.into();
        }
        let signing_input = format!(
            "{}.{}",
            base64url(br#"{"typ":"JWT","alg":"ES256"}"#),
            base64url(claims.to_string().as_bytes())
        );
        let sig = self
            .pair
            .sign(&SystemRandom::new(), signing_input.as_bytes())
            .expect("the system's random number generator failed");
        format!("{signing_input}.{}", base64url(sig.as_ref()))
    }
}

/// A subscription's keys: the browser's (or UnifiedPush app's) public key
/// and auth secret.
pub(crate) struct PushKeys {
    pub(crate) p256dh: [u8; 65],
    pub(crate) auth: [u8; 16],
}

impl PushKeys {
    pub(crate) fn parse(p256dh_b64: &str, auth_b64: &str) -> Result<PushKeys, WebPushError> {
        let p256dh: [u8; 65] = base64url_decode(p256dh_b64)
            .and_then(|v| v.try_into().ok())
            .ok_or(WebPushError::BadKey)?;
        let auth: [u8; 16] = base64url_decode(auth_b64)
            .and_then(|v| v.try_into().ok())
            .ok_or(WebPushError::BadKey)?;
        if p256dh[0] != 0x04 {
            return Err(WebPushError::BadKey);
        }
        Ok(PushKeys { p256dh, auth })
    }

    /// Keys as stored: the 65-byte public key and the 16-byte auth secret.
    pub(crate) fn from_bytes(p256dh: &[u8], auth: &[u8]) -> Result<PushKeys, WebPushError> {
        let p256dh: [u8; 65] = p256dh.try_into().map_err(|_| WebPushError::BadKey)?;
        let auth: [u8; 16] = auth.try_into().map_err(|_| WebPushError::BadKey)?;
        if p256dh[0] != 0x04 {
            return Err(WebPushError::BadKey);
        }
        Ok(PushKeys { p256dh, auth })
    }
}

/// Encrypts `plaintext` for the subscription with a fresh key and salt.
pub(crate) fn encrypt(keys: &PushKeys, plaintext: &[u8]) -> Result<Vec<u8>, WebPushError> {
    let rng = SystemRandom::new();
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
        .map_err(|_| WebPushError::Crypto)?;
    let as_public: [u8; 65] = private
        .compute_public_key()
        .map_err(|_| WebPushError::Crypto)?
        .as_ref()
        .try_into()
        .map_err(|_| WebPushError::Crypto)?;
    let ecdh = agreement::agree_ephemeral(
        private,
        &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, keys.p256dh),
        |secret| secret.to_vec(),
    )
    .map_err(|_| WebPushError::BadKey)?;
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| WebPushError::Crypto)?;
    Ok(encrypt_with(&ecdh, &as_public, &salt, keys, plaintext))
}

/// The receiving side of [`encrypt`], for tests (see `crate::testing`).
pub(crate) fn decrypt(
    private: agreement::EphemeralPrivateKey,
    keys: &PushKeys,
    body: &[u8],
) -> Option<Vec<u8>> {
    let salt: [u8; 16] = body.get(..16)?.try_into().ok()?;
    let as_public: [u8; 65] = body.get(21..86)?.try_into().ok()?;
    let ecdh = agreement::agree_ephemeral(
        private,
        &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public),
        |s| s.to_vec(),
    )
    .ok()?;
    let (cek, nonce) = derive(&ecdh, &as_public, &salt, keys);
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).ok()?);
    let mut record = body.get(86..)?.to_vec();
    let plain = key
        .open_in_place(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut record,
        )
        .ok()?;
    let end = plain.iter().rposition(|&b| b != 0)?;
    (plain[end] == 0x02).then(|| plain[..end].to_vec())
}

/// Output length for `hkdf::Prk::expand`.
struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand<const N: usize>(prk: &hkdf::Prk, info: &[&[u8]]) -> [u8; N] {
    let mut out = [0u8; N];
    prk.expand(info, Len(N))
        .and_then(|okm| okm.fill(&mut out))
        .expect("HKDF output length is within bounds");
    out
}

/// RFC 8291 section 3.3-3.4 and RFC 8188: the content encryption key and
/// the nonce.
fn derive(
    ecdh_secret: &[u8],
    as_public: &[u8; 65],
    salt: &[u8; 16],
    keys: &PushKeys,
) -> ([u8; 16], [u8; 12]) {
    let prk_key = hkdf::Salt::new(hkdf::HKDF_SHA256, &keys.auth).extract(ecdh_secret);
    let ikm: [u8; 32] = expand(&prk_key, &[b"WebPush: info\0", &keys.p256dh, as_public]);
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(&ikm);
    let cek = expand(&prk, &[b"Content-Encoding: aes128gcm\0"]);
    let nonce = expand(&prk, &[b"Content-Encoding: nonce\0"]);
    (cek, nonce)
}

/// [`encrypt`] with the ECDH secret, ephemeral public key and salt given,
/// so the RFC's test vector can drive it.
fn encrypt_with(
    ecdh_secret: &[u8],
    as_public: &[u8; 65],
    salt: &[u8; 16],
    keys: &PushKeys,
    plaintext: &[u8],
) -> Vec<u8> {
    let (cek, nonce) = derive(ecdh_secret, as_public, salt, keys);

    let mut out = Vec::with_capacity(86 + plaintext.len() + 1 + 16);
    out.extend_from_slice(salt);
    out.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    out.push(65);
    out.extend_from_slice(as_public);

    let mut record = plaintext.to_vec();
    record.push(0x02); // last-record padding delimiter
    let key = aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_128_GCM, &cek).expect("a 16-byte AES-128 key"),
    );
    key.seal_in_place_append_tag(
        aead::Nonce::assume_unique_for_key(nonce),
        aead::Aad::empty(),
        &mut record,
    )
    .expect("sealing a small record");
    out.extend_from_slice(&record);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::secret::{base64url, base64url_decode};
    use ring::{aead, agreement, rand::SystemRandom, signature};

    fn b(s: &str) -> Vec<u8> {
        base64url_decode(s).unwrap()
    }

    #[test]
    fn rfc8291_appendix_a_vector() {
        let ua_public = b(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let as_public = b(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        let auth = b("BTBZMqHH6r4Tts7J_aSIgg");
        let salt = b("DGv6ra1nlYgDCS1FRnbzlw");
        let ecdh = b("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let plaintext = b"When I grow up, I want to be a watermelon";
        assert_eq!(
            b("V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24"),
            plaintext
        );
        let body = b(concat!(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml",
            "mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT",
            "pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        ));
        let keys = PushKeys {
            p256dh: ua_public.try_into().unwrap(),
            auth: auth.try_into().unwrap(),
        };
        let got = encrypt_with(
            &ecdh,
            &as_public.try_into().unwrap(),
            &salt.try_into().unwrap(),
            &keys,
            plaintext,
        );
        assert_eq!(got, body);
    }

    #[test]
    fn round_trip_through_a_receiver() {
        let rng = SystemRandom::new();
        let ua_priv =
            agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let ua_public: [u8; 65] = ua_priv
            .compute_public_key()
            .unwrap()
            .as_ref()
            .try_into()
            .unwrap();
        let auth = [7u8; 16];
        let keys = PushKeys {
            p256dh: ua_public,
            auth,
        };

        let msg = encrypt(&keys, br#"{"t":"sync"}"#).unwrap();
        let salt: [u8; 16] = msg[..16].try_into().unwrap();
        assert_eq!(u32::from_be_bytes(msg[16..20].try_into().unwrap()), 4096);
        assert_eq!(msg[20], 65);
        let as_public: [u8; 65] = msg[21..86].try_into().unwrap();
        let ecdh = agreement::agree_ephemeral(
            ua_priv,
            &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, as_public),
            |s| s.to_vec(),
        )
        .unwrap();

        let (cek, nonce) = derive(&ecdh, &as_public, &salt, &keys);
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek).unwrap());
        let mut record = msg[86..].to_vec();
        let plain = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        assert_eq!(plain, b"{\"t\":\"sync\"}\x02");
    }

    #[test]
    fn two_messages_differ() {
        let rng = SystemRandom::new();
        let ua = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let keys = PushKeys {
            p256dh: ua
                .compute_public_key()
                .unwrap()
                .as_ref()
                .try_into()
                .unwrap(),
            auth: [1; 16],
        };
        let a = encrypt(&keys, b"x").unwrap();
        let c = encrypt(&keys, b"x").unwrap();
        assert_ne!(a[..16], c[..16], "salt");
        assert_ne!(a[21..86], c[21..86], "key");
        assert_ne!(a, c);
    }

    #[test]
    fn push_keys_reject_bad_input() {
        let rng = SystemRandom::new();
        let ua = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let good = base64url(ua.compute_public_key().unwrap().as_ref());
        let auth = base64url(&[9u8; 16]);
        let keys = PushKeys::parse(&good, &auth).unwrap();
        assert_eq!(keys.auth, [9u8; 16]);
        assert_eq!(keys.p256dh[0], 4);

        assert!(PushKeys::parse(&base64url(&[4u8; 64]), &auth).is_err());
        assert!(PushKeys::parse(&base64url(&[4u8; 66]), &auth).is_err());
        assert!(PushKeys::parse(&good, &base64url(&[9u8; 15])).is_err());
        assert!(PushKeys::parse(&good, &base64url(&[9u8; 17])).is_err());
        assert!(PushKeys::parse("not base64!", &auth).is_err());
        assert!(PushKeys::parse(&good, "a+b/").is_err());
        let mut compressed = [4u8; 65];
        compressed[0] = 3;
        assert!(PushKeys::parse(&base64url(&compressed), &auth).is_err());
    }

    #[test]
    fn vapid_jwt_verifies() {
        let key = VapidKey::generate();
        let public = base64url_decode(&key.public_key_b64()).unwrap();
        assert_eq!(public.len(), 65);
        assert_eq!(public[0], 4);

        let jwt = key.jwt(
            "https://push.example.net",
            1_700_000_000,
            Some("mailto:a@b.c"),
        );
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header = String::from_utf8(b(parts[0])).unwrap();
        assert_eq!(header, r#"{"typ":"JWT","alg":"ES256"}"#);
        let claims: serde_json::Value = serde_json::from_slice(&b(parts[1])).unwrap();
        assert_eq!(claims["aud"], "https://push.example.net");
        assert_eq!(claims["exp"], 1_700_000_000);
        assert_eq!(claims["sub"], "mailto:a@b.c");
        let sig = b(parts[2]);
        assert_eq!(sig.len(), 64);
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &public)
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig)
            .unwrap();

        let no_sub = key.jwt("https://x", 5, None);
        let claims: serde_json::Value =
            serde_json::from_slice(&b(no_sub.split('.').nth(1).unwrap())).unwrap();
        assert!(claims.get("sub").is_none());

        let again = VapidKey::from_pkcs8(key.pkcs8()).unwrap();
        assert_eq!(again.public_key_b64(), key.public_key_b64());
        assert!(VapidKey::from_pkcs8(b"junk").is_err());
    }
}
