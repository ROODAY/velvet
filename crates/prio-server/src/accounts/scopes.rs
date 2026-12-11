//! Token scopes, GitHub-style. Device sessions have every scope; a token has
//! the ones chosen when it was created, and always `sync`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A set of scopes. [`Scopes::parse`] and deserializing always add [`Scopes::SYNC`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scopes(u8);

/// Every scope's name and bit, sorted by name (the serialized order).
const NAMES: [(&str, Scopes); 6] = [
    ("account:read", Scopes::ACCOUNT_READ),
    ("devices:write", Scopes::DEVICES_WRITE),
    ("pair", Scopes::PAIR),
    ("sync", Scopes::SYNC),
    ("taskwarrior", Scopes::TASKWARRIOR),
    ("tokens:write", Scopes::TOKENS_WRITE),
];

impl Scopes {
    /// `sync`: sync on the session route and push registration.
    pub const SYNC: Scopes = Scopes(1);
    /// `account:read`: `me` and the session list.
    pub const ACCOUNT_READ: Scopes = Scopes(1 << 1);
    /// `devices:write`: revoke other sessions and tokens.
    pub const DEVICES_WRITE: Scopes = Scopes(1 << 2);
    /// `tokens:write`: create tokens, with at most the creator's scopes.
    pub const TOKENS_WRITE: Scopes = Scopes(1 << 3);
    /// `pair`: create pairing grants.
    pub const PAIR: Scopes = Scopes(1 << 4);
    /// `taskwarrior`: turn Allow Taskwarrior on or off.
    pub const TASKWARRIOR: Scopes = Scopes(1 << 5);
    /// Every scope: what a device session has.
    pub const ALL: Scopes = Scopes((1 << 6) - 1);

    /// The scopes named in `names`, plus `sync`. An unknown name is an error.
    pub fn parse(names: &[String]) -> Result<Scopes, String> {
        names.iter().try_fold(Scopes::SYNC, |acc, name| {
            NAMES
                .iter()
                .find(|(n, _)| *n == name.as_str())
                .map(|&(_, s)| acc.union(s))
                .ok_or_else(|| format!("unknown scope: {name}"))
        })
    }

    /// Whether every scope in `other` is in `self`.
    pub fn contains(self, other: Scopes) -> bool {
        self.0 & other.0 == other.0
    }

    /// The scopes in either set.
    pub fn union(self, other: Scopes) -> Scopes {
        Scopes(self.0 | other.0)
    }

    /// The scopes' names, sorted.
    pub fn names(self) -> Vec<&'static str> {
        NAMES
            .iter()
            .filter(|&&(_, s)| self.contains(s))
            .map(|&(n, _)| n)
            .collect()
    }
}

impl Serialize for Scopes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.names().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Scopes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Scopes, D::Error> {
        let names = Vec::<String>::deserialize(deserializer)?;
        Scopes::parse(&names).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn sync_is_always_set() {
        let s = Scopes::parse(&[]).unwrap();
        assert_eq!(s, Scopes::SYNC);
        assert_eq!(s.names(), vec!["sync"]);
        let s = Scopes::parse(&strings(&["pair"])).unwrap();
        assert!(s.contains(Scopes::SYNC));
        assert!(s.contains(Scopes::PAIR));
        assert!(!s.contains(Scopes::TASKWARRIOR));
    }

    #[test]
    fn unknown_scopes_are_errors() {
        assert_eq!(
            Scopes::parse(&strings(&["sync", "admin"])),
            Err("unknown scope: admin".to_string())
        );
    }

    #[test]
    fn all_has_every_scope_and_contains_is_a_superset_check() {
        let every = strings(&[
            "sync",
            "account:read",
            "devices:write",
            "tokens:write",
            "pair",
            "taskwarrior",
        ]);
        assert_eq!(Scopes::parse(&every).unwrap(), Scopes::ALL);
        let some = Scopes::parse(&strings(&["account:read", "pair"])).unwrap();
        assert!(Scopes::ALL.contains(some));
        assert!(!some.contains(Scopes::ALL));
        assert!(some.contains(some));
    }

    #[test]
    fn serde_is_a_sorted_list() {
        let s = Scopes::parse(&strings(&["tokens:write", "account:read"])).unwrap();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"["account:read","sync","tokens:write"]"#);
        assert_eq!(serde_json::from_str::<Scopes>(&json).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<Scopes>(r#"["taskwarrior"]"#).unwrap(),
            Scopes::TASKWARRIOR.union(Scopes::SYNC)
        );
        assert!(serde_json::from_str::<Scopes>(r#"["nope"]"#).is_err());
    }
}
