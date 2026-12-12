//! The account encryption key: 32 random bytes with two written forms
//! (24 words, 43-character raw) and two secret formats.
//!
//! Error messages never contain any part of the input, only positions.

use crate::error::{PrioError, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;

/// 32 bytes of key material. Debug is redacted and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct EncryptionKey([u8; 32]);

impl std::fmt::Debug for EncryptionKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EncryptionKey(<redacted>)")
    }
}

/// How a key becomes the bytes TaskChampion encrypts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFormat {
    /// Format 1: the 32 raw bytes (what Prio 0.3's keys used; migrated
    /// accounts keep it).
    Legacy = 1,
    /// Format 2: the ASCII bytes of the 43-character raw string.
    ///
    /// This matches Taskwarrior 3, so `task` can sync the same account with
    /// `sync.encryption_secret=<raw string>`. Checked against
    /// `GothenburgBitFactory/taskwarrior` tag v3.4.1:
    /// - `src/commands/CmdSync.cpp:73`:
    ///   `std::string encryption_secret = Context::getContext().config.get("sync.encryption_secret");`
    /// - `src/commands/CmdSync.cpp:149`: `replica->sync_to_remote(server_url, tc::uuid_from_string(client_id), encryption_secret, avoid_snapshots);`
    /// - `src/taskchampion-cpp/src/lib.rs:614` (`sync_to_remote`, with the same
    ///   at 632, 654, 671 and 691 for the other servers):
    ///   `encryption_secret: encryption_secret.as_bytes().to_vec(),`
    ///
    /// So the config string's bytes are the secret, unchanged.
    Raw = 2,
}

impl KeyFormat {
    pub fn from_u8(n: u8) -> Result<KeyFormat> {
        match n {
            1 => Ok(KeyFormat::Legacy),
            2 => Ok(KeyFormat::Raw),
            _ => Err(PrioError::InvalidInput("unknown key format".into())),
        }
    }
}

/// A parsed key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedKey {
    pub key: EncryptionKey,
}

/// What a pasted Prio 0.3 key (`prio1:…`) gets. Only this prefix check is
/// left of that form.
pub const KEY_FROM_03: &str = "Keys from Prio 0.3 can't be used. Enter the 24 words, or set this device up with a code from a signed-in device.";

fn bad(msg: &str) -> PrioError {
    PrioError::InvalidInput(format!("invalid key: {msg}"))
}

impl EncryptionKey {
    pub fn generate() -> EncryptionKey {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).expect("operating system randomness is available");
        EncryptionKey(b)
    }

    /// 24 lowercase BIP-39 words, single spaces.
    pub fn to_words(&self) -> String {
        bip39::Mnemonic::from_entropy(&self.0)
            .expect("32 bytes is valid entropy")
            .words()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// base64url without padding: 43 characters.
    pub fn to_raw(&self) -> String {
        B64.encode(self.0)
    }

    pub fn secret(&self, format: KeyFormat) -> Vec<u8> {
        match format {
            KeyFormat::Legacy => self.0.to_vec(),
            KeyFormat::Raw => self.to_raw().into_bytes(),
        }
    }
}

fn parse_words(input: &str) -> Result<EncryptionKey> {
    let lower = input.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() != 24 {
        return Err(bad(&format!("expected 24 words, got {}", words.len())));
    }
    for (i, w) in words.iter().enumerate() {
        if bip39::Language::English.find_word(w).is_none() {
            return Err(bad(&format!("word {} isn't in the word list", i + 1)));
        }
    }
    let m = bip39::Mnemonic::parse_in_normalized(bip39::Language::English, &words.join(" "))
        .map_err(|_| bad("these words have a typo: the checksum doesn't match"))?;
    let entropy = m.to_entropy();
    let bytes: [u8; 32] = entropy
        .try_into()
        .map_err(|_| bad("expected 24 words, got a different length"))?;
    Ok(EncryptionKey(bytes))
}

/// The key if `t` is in the 43-character raw form (`=` padding allowed);
/// `None` if it isn't shaped like one.
fn raw_key(t: &str) -> Result<Option<EncryptionKey>> {
    let raw = t.trim_end_matches('=');
    if raw.len() == 43
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        let bytes = B64.decode(raw).map_err(|_| bad("not a valid raw key"))?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| bad("not a valid raw key"))?;
        return Ok(Some(EncryptionKey(bytes)));
    }
    Ok(None)
}

/// Accepts only the 43-character raw key (pairing codes carry no other form).
pub fn parse_raw(input: &str) -> Result<EncryptionKey> {
    raw_key(input.trim())?.ok_or_else(|| bad("expected the 43-character key"))
}

/// Accepts the 43-character raw key or 24 words. A Prio 0.3 key gets
/// [`KEY_FROM_03`], a Prio 0.3 link [`LINK_FROM_03`](crate::pairing::LINK_FROM_03).
pub fn parse_key(input: &str) -> Result<ParsedKey> {
    let t = input.trim();
    if crate::pairing::is_link_from_03(t) {
        return Err(PrioError::InvalidInput(crate::pairing::LINK_FROM_03.into()));
    }
    if t.get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("prio://"))
    {
        return Err(bad(
            "this is a pairing code: use it to set up the device, not as a key",
        ));
    }
    if t.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("prio1:")) {
        return Err(PrioError::InvalidInput(KEY_FROM_03.into()));
    }
    if let Some(key) = raw_key(t)? {
        return Ok(ParsedKey { key });
    }
    if t.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .count()
        > 1
    {
        return Ok(ParsedKey {
            key: parse_words(t)?,
        });
    }
    Err(bad("not a key: enter the 24 words or the 43-character key"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(b: u8) -> EncryptionKey {
        EncryptionKey([b; 32])
    }
    fn rep(w: &str, n: usize) -> String {
        vec![w; n].join(" ")
    }
    fn err(s: &str) -> String {
        match parse_key(s) {
            Err(PrioError::InvalidInput(m)) => m,
            other => panic!("expected InvalidInput, got {other:?}"),
        }
    }

    #[test]
    fn bip39_vectors() {
        let v7f = "legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth title";
        let v80 = "letter advice cage absurd amount doctor acoustic avoid letter advice cage absurd amount doctor acoustic avoid letter advice cage absurd amount doctor acoustic bless";
        let cases = [
            (0x00, format!("{} art", rep("abandon", 23))),
            (0x7f, v7f.to_string()),
            (0x80, v80.to_string()),
            (0xff, format!("{} vote", rep("zoo", 23))),
        ];
        for (b, words) in cases {
            assert_eq!(key(b).to_words(), words);
            assert_eq!(parse_key(&words).unwrap().key, key(b));
        }
    }

    #[test]
    fn words_and_raw_round_trip() {
        let k = EncryptionKey::generate();
        assert_eq!(parse_key(&k.to_words()).unwrap().key, k);
        assert_eq!(parse_key(&k.to_raw()).unwrap().key, k);
    }

    #[test]
    fn word_input_is_forgiving() {
        let zoo = format!("{} vote", rep("zoo", 23));
        let messy = format!("  ZOO, zoo\nzoo {}  ", zoo.splitn(4, ' ').nth(3).unwrap());
        assert_eq!(parse_key(&messy).unwrap().key, key(0xff));
        assert_eq!(
            err(&rep("zoo", 23)),
            "invalid key: expected 24 words, got 23"
        );
        assert_eq!(
            err(&rep("zoo", 25)),
            "invalid key: expected 24 words, got 25"
        );
        let mut w: Vec<&str> = zoo.split(' ').collect();
        w[6] = "zzzz";
        assert_eq!(
            err(&w.join(" ")),
            "invalid key: word 7 isn't in the word list"
        );
        let mut w: Vec<&str> = zoo.split(' ').collect();
        w.swap(0, 23);
        assert!(err(&w.join(" ")).contains("checksum"));
        let k = key(3);
        assert_eq!(parse_key(&format!(" {}= \n", k.to_raw())).unwrap().key, k);
    }

    #[test]
    fn errors_never_echo_the_key() {
        let zoo = format!("{} vote", rep("zoo", 23));
        let mut typo: Vec<&str> = zoo.split(' ').collect();
        typo[6] = "qqqqzzzz";
        let mut swapped: Vec<&str> = "legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth useful legal winner thank year wave sausage worth title"
            .split(' ')
            .collect();
        swapped.swap(0, 1);
        let inputs = [
            rep("abandon", 23),
            rep("abandon", 25),
            typo.join(" "),
            swapped.join(" "),
            "prio1:qwertyuiopasdf".to_string(),
            "qwertyuiopasdfghjkl".to_string(),
            format!("{}!", key(9).to_raw()),
            "prio://pair?server=zzzzqqqq&grant=g&key=abcdefghij".into(),
        ];
        for input in inputs {
            let e = err(&input);
            let lower = input.to_lowercase();
            for word in lower.split(|c: char| !c.is_alphanumeric()) {
                // "pair" is a message's own word.
                if word.len() >= 4 && word != "pair" {
                    assert!(!e.contains(word), "{e:?} echoes {word:?}");
                }
            }
            // Any 8-character piece of a single-token input, too (the fixed
            // message text may share short runs with word lists).
            let chars: Vec<char> = input.chars().collect();
            for w in chars.windows(8).filter(|_| !input.contains(' ')) {
                let s: String = w.iter().collect();
                assert!(!e.contains(&s), "{e:?} echoes {s:?}");
            }
        }
    }

    #[test]
    fn formats() {
        let k = key(0x11);
        assert_eq!(k.secret(KeyFormat::Legacy), vec![0x11; 32]);
        assert_eq!(k.secret(KeyFormat::Raw), k.to_raw().as_bytes());
        assert_eq!(k.secret(KeyFormat::Raw).len(), 43);
        assert_eq!(KeyFormat::from_u8(1).unwrap(), KeyFormat::Legacy);
        assert_eq!(KeyFormat::from_u8(2).unwrap(), KeyFormat::Raw);
        assert!(KeyFormat::from_u8(3).is_err());
    }

    #[test]
    fn debug_is_redacted() {
        let k = key(0x42);
        assert_eq!(format!("{k:?}"), "EncryptionKey(<redacted>)");
        let p = ParsedKey { key: k };
        assert!(!format!("{p:?}").contains(&key(0x42).to_raw()));
    }

    #[test]
    fn pairing_code_in_key_prompt_is_explained() {
        assert!(err("PRIO://pair?server=x").contains("this is a pairing code"));
        let e = err("prio://pair?server=x&grant=y&key=z");
        assert_eq!(
            e,
            "invalid key: this is a pairing code: use it to set up the device, not as a key"
        );
    }

    #[test]
    fn prio1_key_gets_the_03_message() {
        for input in ["prio1:abc", " prio1:abc\n", "PRIO1:abc"] {
            assert_eq!(
                err(input),
                "Keys from Prio 0.3 can't be used. Enter the 24 words, or set this device up with a code from a signed-in device."
            );
            assert_eq!(err(input), KEY_FROM_03);
        }
    }

    #[test]
    fn join_link_gets_the_03_link_message() {
        for input in ["prio://join?key=x", " Prio://JOIN?key=x\n", "prio://join"] {
            assert_eq!(
                err(input),
                "Links from Prio 0.3 can't be used. Get a new setup code from a signed-in device.",
                "{input}"
            );
            assert_eq!(err(input), crate::pairing::LINK_FROM_03);
        }
        // Any other link is still a pairing code.
        assert!(err("prio://joinx?key=x").contains("this is a pairing code"));
    }

    #[test]
    fn parse_raw_takes_only_the_raw_form() {
        let k = key(5);
        assert_eq!(parse_raw(&k.to_raw()).unwrap(), k);
        assert_eq!(parse_raw(&format!(" {}= ", k.to_raw())).unwrap(), k);
        assert!(parse_raw(&k.to_words()).is_err());
        assert!(parse_raw(&format!("prio1:{}", k.to_raw())).is_err());
        assert!(parse_raw("short").is_err());
    }
}
