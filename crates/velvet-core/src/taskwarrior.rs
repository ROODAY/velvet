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

/// The minimum Taskwarrior: 3.6 reads and writes TaskChampion's iterative
/// tasks, which Velvet's repeats are.
pub const MIN_VERSION_TEXT: &str = "Velvet needs Taskwarrior 3.6 or later";

/// Taskwarrior's `report.all.filter` that hides Velvet's records (the lists
/// and the settings) from `task all`, `task export all` and `task tags`.
pub const HIDE_FILTER: &str = "velvet_kind.none:";

/// The `report.all.filter` to write: [`HIDE_FILTER`], or the user's own
/// filter (`task _get rc.report.all.filter`) kept, as `(<theirs>) <hide>`.
/// A blank filter counts as unset, and a value this function wrote earlier
/// (the include is already in the taskrc) comes back unchanged.
pub fn merged_all_filter(existing: Option<&str>) -> String {
    let theirs = existing.map(str::trim).unwrap_or_default();
    if theirs.is_empty() || theirs == HIDE_FILTER {
        return HIDE_FILTER.to_string();
    }
    if theirs.ends_with(&format!(") {HIDE_FILTER}")) {
        return theirs.to_string();
    }
    format!("({theirs}) {HIDE_FILTER}")
}

/// Checks the output of `task --version` (`3.6.0`) against the minimum.
/// Output that isn't a version passes: the caller prints
/// [`MIN_VERSION_TEXT`] when [`parse_task_version`] gives `None`.
pub fn check_task_version(output: &str) -> Result<(), String> {
    match parse_task_version(output) {
        Some((major, minor, _)) if (major, minor) < (3, 6) => {
            Err(format!("{MIN_VERSION_TEXT} (found {})", output.trim()))
        }
        _ => Ok(()),
    }
}

/// The `(major, minor, patch)` at the start of `task --version`'s output.
pub fn parse_task_version(output: &str) -> Option<(u32, u32, u32)> {
    let word = output.split_whitespace().next()?;
    let mut parts = word.split('.');
    let mut num = || {
        let p = parts.next()?;
        let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<u32>().ok()
    };
    let major = num()?;
    let minor = num()?;
    Some((major, minor, num().unwrap_or(0)))
}

impl TaskwarriorSettings {
    /// The `name=value` lines for `.taskrc`, each ending in `\n`: the three
    /// sync settings, then the lines that hide Velvet's records.
    pub fn taskrc(&self) -> String {
        self.taskrc_with(None)
    }

    /// [`taskrc`](Self::taskrc) for a user whose own `report.all.filter` is
    /// `existing` (see [`merged_all_filter`]).
    pub fn taskrc_with(&self, existing: Option<&str>) -> String {
        format!(
            "sync.server.url={}\nsync.server.client_id={}\nsync.encryption_secret={}\nuda.velvet_kind.type=string\nuda.velvet_kind.label=Velvet\nreport.all.filter={}\n",
            self.server_url,
            self.client_id,
            self.encryption_secret,
            merged_all_filter(existing)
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
                "sync.server.url=https://x.test/sync/s/{TOKEN}/\nsync.server.client_id=c1\nsync.encryption_secret={}\nuda.velvet_kind.type=string\nuda.velvet_kind.label=Velvet\nreport.all.filter=velvet_kind.none:\n",
                key.to_raw()
            )
        );
        assert_eq!(s.encryption_secret.len(), 43);
    }

    #[test]
    fn taskrc_includes_hiding_lines() {
        let (s, _) = sample();
        let rc = s.taskrc();
        assert!(rc.contains("\nuda.velvet_kind.type=string\n"), "{rc}");
        assert!(rc.contains("\nuda.velvet_kind.label=Velvet\n"), "{rc}");
        assert!(
            rc.ends_with("\nreport.all.filter=velvet_kind.none:\n"),
            "{rc}"
        );
        let merged = s.taskrc_with(Some("status:pending"));
        assert!(
            merged.ends_with("\nreport.all.filter=(status:pending) velvet_kind.none:\n"),
            "{merged}"
        );
    }

    #[test]
    fn merged_filter_with_and_without_existing() {
        assert_eq!(merged_all_filter(None), "velvet_kind.none:");
        assert_eq!(merged_all_filter(Some("")), "velvet_kind.none:");
        assert_eq!(merged_all_filter(Some("  \n")), "velvet_kind.none:");
        assert_eq!(
            merged_all_filter(Some("project:Home or +work\n")),
            "(project:Home or +work) velvet_kind.none:"
        );
        // Running `velvet taskwarrior` again reads back its own line.
        assert_eq!(
            merged_all_filter(Some("velvet_kind.none:")),
            "velvet_kind.none:"
        );
        assert_eq!(
            merged_all_filter(Some("(+work) velvet_kind.none:")),
            "(+work) velvet_kind.none:"
        );
    }

    #[test]
    fn version_check() {
        assert_eq!(check_task_version("3.6.0\n"), Ok(()));
        assert_eq!(check_task_version("3.7.1"), Ok(()));
        assert_eq!(check_task_version("4.0.0"), Ok(()));
        assert_eq!(
            check_task_version("3.5.0\n"),
            Err("Velvet needs Taskwarrior 3.6 or later (found 3.5.0)".to_string())
        );
        assert!(check_task_version("2.6.2").is_err());
        assert!(check_task_version("3.4.2").is_err());
        // Not a version: passes, and the caller prints the requirement.
        assert_eq!(check_task_version("hello"), Ok(()));
        assert_eq!(check_task_version(""), Ok(()));
        assert_eq!(parse_task_version("hello"), None);
        assert_eq!(parse_task_version("3.6.0"), Some((3, 6, 0)));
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
