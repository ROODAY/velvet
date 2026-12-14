//! Pairing codes: `velvettasks://pair?server=..&grant=..&key=..`.

use crate::error::{Result, VelvetError};
use crate::key::EncryptionKey;
use crate::sync::ServerUrl;

#[derive(Debug, Clone, PartialEq)]
pub enum PairCode {
    Pair {
        server: ServerUrl,
        grant: String,
        key: EncryptionKey,
    },
}

/// What a pairing code starts with.
pub const SCHEME: &str = "velvettasks://";

/// The refusal of a code made by Prio, before the rename.
const OLD_CODE: &str = "This setup code is from Prio. Make a new one in Velvet.";

fn bad(msg: &str) -> VelvetError {
    VelvetError::InvalidInput(format!("invalid pairing code: {msg}"))
}

/// JS `encodeURIComponent`: everything but `A-Z a-z 0-9 - _ . ! ~ * ' ( )`.
fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `decodeURIComponent`, without `+` handling. `None` for a bad escape.
fn decode_component(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            // `from_str_radix` alone would take "+f".
            if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

impl PairCode {
    pub fn pair_link(server: &ServerUrl, grant: &str, key: &EncryptionKey) -> String {
        format!(
            "{SCHEME}pair?server={}&grant={}&key={}",
            encode_component(server.as_str()),
            encode_component(grant),
            key.to_raw()
        )
    }

    pub fn parse(input: &str) -> Result<PairCode> {
        let t: String = input.split_whitespace().collect();
        if t.get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("prio://"))
        {
            return Err(VelvetError::InvalidInput(OLD_CODE.into()));
        }
        let Some(rest) = t
            .get(..SCHEME.len())
            .filter(|p| p.eq_ignore_ascii_case(SCHEME))
            .map(|_| &t[SCHEME.len()..])
        else {
            return Err(bad("expected a velvettasks:// link"));
        };
        let (head, query) = rest.split_once('?').unwrap_or((rest, ""));
        let kind = head.trim_end_matches('/').to_ascii_lowercase();
        let mut server = None;
        let mut grant = None;
        let mut key = None;
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let slot = match k {
                "server" => &mut server,
                "grant" => &mut grant,
                "key" => &mut key,
                _ => continue,
            };
            let v = decode_component(v).ok_or_else(|| bad(&format!("bad escape in {k}")))?;
            *slot = Some(v);
        }
        let server = server.filter(|s| !s.is_empty());
        let key = key.filter(|s| !s.is_empty());
        match kind.as_str() {
            "pair" => {
                let server = server.ok_or_else(|| bad("missing server"))?;
                let grant = grant
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| bad("missing grant"))?;
                let key = key.ok_or_else(|| bad("missing key"))?;
                // Raw only: words have no place in a pair link.
                let parsed =
                    crate::key::parse_raw(&key).map_err(|_| bad("the key isn't a valid key"))?;
                Ok(PairCode::Pair {
                    server: ServerUrl::parse(&server)
                        .map_err(|_| bad("the server isn't a valid URL"))?,
                    grant,
                    key: parsed,
                })
            }
            _ => Err(bad("unknown kind of link")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_link_round_trips() {
        let server = ServerUrl::parse("https://tasks.example.com:8443/sync/a/b").unwrap();
        let key = EncryptionKey::generate();
        let link = PairCode::pair_link(&server, "grant_abc-123", &key);
        assert_eq!(
            link,
            format!(
                "velvettasks://pair?server=https%3A%2F%2Ftasks.example.com%3A8443%2Fsync%2Fa%2Fb&grant=grant_abc-123&key={}",
                key.to_raw()
            )
        );
        assert_eq!(
            PairCode::parse(&link).unwrap(),
            PairCode::Pair {
                server,
                grant: "grant_abc-123".into(),
                key: key.clone()
            }
        );
        let plain = ServerUrl::parse("https://tasks.example.com/sync").unwrap();
        assert!(
            PairCode::pair_link(&plain, "g", &key)
                .contains("server=https%3A%2F%2Ftasks.example.com%2Fsync&")
        );
        // Order and unknown parameters don't matter; whitespace is dropped.
        let shuffled = format!(
            "velvettasks://pair?x=1&key={}&grant=g&server=https%3A%2F%2Fa.example\n",
            key.to_raw()
        );
        assert!(matches!(
            PairCode::parse(&shuffled).unwrap(),
            PairCode::Pair { grant, .. } if grant == "g"
        ));
    }

    #[test]
    fn a_join_link_or_velvet1_key_gets_the_generic_error() {
        for (input, want) in [
            (
                "velvettasks://join?key=x",
                "invalid pairing code: unknown kind of link",
            ),
            (
                "Velvettasks://JOIN?key=x",
                "invalid pairing code: unknown kind of link",
            ),
            (
                "velvettasks://join?server=https%3A%2F%2Fa.b&key=prio1:abc",
                "invalid pairing code: unknown kind of link",
            ),
            (
                " velvettasks://join\n",
                "invalid pairing code: unknown kind of link",
            ),
            (
                "prio1:abc",
                "invalid pairing code: expected a velvettasks:// link",
            ),
            (
                " PRIO1:abc\n",
                "invalid pairing code: expected a velvettasks:// link",
            ),
        ] {
            match PairCode::parse(input) {
                Err(VelvetError::InvalidInput(m)) => assert_eq!(m, want, "{input}"),
                other => panic!("{input}: expected InvalidInput, got {other:?}"),
            }
        }
    }

    #[test]
    fn pairing_code_uses_velvettasks_scheme() {
        let server = ServerUrl::parse("https://a.example").unwrap();
        let link = PairCode::pair_link(&server, "g", &EncryptionKey::generate());
        assert!(link.starts_with("velvettasks://pair?"), "{link}");
    }

    #[test]
    fn old_prio_code_is_refused_clearly() {
        let key = EncryptionKey::generate().to_raw();
        for input in [
            format!("prio://pair?server=https%3A%2F%2Fa.b&grant=g&key={key}"),
            format!(" PRIO://Pair?server=x&grant=g&key={key}\n"),
        ] {
            match PairCode::parse(&input) {
                Err(VelvetError::InvalidInput(m)) => {
                    assert_eq!(m, "This setup code is from Prio. Make a new one in Velvet.")
                }
                other => panic!("expected InvalidInput, got {other:?}"),
            }
        }
    }

    #[test]
    fn missing_parameters_are_named() {
        let key = EncryptionKey::generate().to_raw();
        let e = |s: &str| PairCode::parse(s).unwrap_err().to_string();
        assert!(e(&format!("velvettasks://pair?grant=g&key={key}")).contains("missing server"));
        assert!(
            e(&format!(
                "velvettasks://pair?server=https%3A%2F%2Fa.b&key={key}"
            ))
            .contains("missing grant")
        );
        assert!(e("velvettasks://pair?server=https%3A%2F%2Fa.b&grant=g").contains("missing key"));
    }

    #[test]
    fn other_schemes_are_refused() {
        for s in [
            "",
            "hello",
            "https://tasks.example.com/sync",
            "velvettasks://other?key=abc",
            "prio2:abc",
        ] {
            assert!(
                matches!(PairCode::parse(s), Err(VelvetError::InvalidInput(_))),
                "{s}"
            );
        }
        // A bad key never shows up in the error.
        let e =
            PairCode::parse("velvettasks://pair?server=https%3A%2F%2Fa.b&grant=g&key=secretsecret")
                .unwrap_err()
                .to_string();
        assert!(!e.contains("secretsecret"));
    }

    #[test]
    fn escapes_are_strict_and_plus_is_a_plus() {
        assert_eq!(decode_component("a%2Bb+c").as_deref(), Some("a+b+c"));
        for bad in ["%+f", "%-1", "% 1", "%4", "%", "%zz", "%f+"] {
            assert_eq!(decode_component(bad), None, "{bad}");
        }
        let key = EncryptionKey::generate().to_raw();
        let link = format!("velvettasks://pair?server=https%3A%2F%2Fa.b&grant=g%+f&key={key}");
        assert!(PairCode::parse(&link).is_err());
    }

    #[test]
    fn pair_link_encodes_the_grant() {
        let server = ServerUrl::parse("https://a.example").unwrap();
        let key = EncryptionKey::generate();
        let grant = "g&key=x y+z#%/é";
        let link = PairCode::pair_link(&server, grant, &key);
        assert!(
            link.contains("&grant=g%26key%3Dx%20y%2Bz%23%25%2F%C3%A9&key="),
            "{link}"
        );
        assert_eq!(
            PairCode::parse(&link).unwrap(),
            PairCode::Pair {
                server,
                grant: grant.into(),
                key
            }
        );
    }

    #[test]
    fn a_pair_links_key_is_raw_only() {
        let k = EncryptionKey::generate();
        let server = "https%3A%2F%2Fa.b";
        for key in [
            encode_component(&k.to_words()),
            k.to_words().replace(' ', "%20"),
            encode_component(&format!("x{}", k.to_raw())),
        ] {
            let link = format!("velvettasks://pair?server={server}&grant=g&key={key}");
            assert!(PairCode::parse(&link).is_err(), "{link}");
        }
        let ok = format!(
            "velvettasks://pair?server={server}&grant=g&key={}",
            k.to_raw()
        );
        assert!(PairCode::parse(&ok).is_ok());
    }

    #[test]
    fn the_scheme_and_kind_ignore_case() {
        let key = EncryptionKey::generate();
        let link = format!(
            "VELVETTASKS://Pair?server=https%3A%2F%2Fa.b&grant=g&key={}",
            key.to_raw()
        );
        assert!(matches!(PairCode::parse(&link), Ok(PairCode::Pair { .. })));
    }

    #[test]
    fn a_server_with_a_query_is_not_a_valid_server() {
        let key = EncryptionKey::generate().to_raw();
        let link = format!(
            "velvettasks://pair?server={}&grant=g&key={key}",
            encode_component("https://a.b/x?y=1")
        );
        assert!(PairCode::parse(&link).is_err());
    }
}
