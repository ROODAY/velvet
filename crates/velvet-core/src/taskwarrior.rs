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

/// The filter that hides Velvet's records (the lists and the settings) from
/// Taskwarrior's reports. In `report.all.filter` it also hides them from
/// `task export all` and `task tags`.
pub const HIDE_FILTER: &str = "velvet_kind.none:";

/// Taskwarrior 3.6's reports that have a filter, with their default
/// filters (`task show report.<name>.filter`). A list record that
/// Taskwarrior modifies becomes `pending`, and one it completes `completed`,
/// so each of these gets [`HIDE_FILTER`]. The defaults are used when `task`
/// can't be asked.
pub const REPORT_FILTERS: &[(&str, &str)] = &[
    ("active", "+PENDING -WAITING +ACTIVE"),
    ("all", ""),
    ("blocked", "+PENDING -WAITING +BLOCKED"),
    ("blocking", "+PENDING -WAITING +BLOCKING"),
    ("completed", "status:completed -WAITING"),
    ("list", "+PENDING -WAITING"),
    ("long", "+PENDING -WAITING"),
    ("ls", "+PENDING -WAITING"),
    ("minimal", "+PENDING -WAITING"),
    ("newest", "+PENDING -WAITING"),
    ("next", "+PENDING -WAITING limit:page"),
    ("oldest", "+PENDING -WAITING"),
    ("overdue", "+PENDING -WAITING +OVERDUE"),
    ("ready", "+READY"),
    (
        "recurring",
        "(+PENDING -WAITING +CHILD) or (status:recurring -WAITING +PARENT)",
    ),
    ("unblocked", "+PENDING -WAITING -BLOCKED"),
    ("waiting", "+WAITING"),
];

/// A report filter to write: [`HIDE_FILTER`] after the filter in place
/// (`task _get rc.report.<name>.filter`), as `(<theirs>) <hide>`. A blank
/// filter gives [`HIDE_FILTER`] alone, and a value this function wrote
/// earlier (the include is already in the taskrc) comes back unchanged.
pub fn merged_filter(existing: &str) -> String {
    let theirs = existing.trim();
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
    /// sync settings, Velvet's attributes, then the report filters that hide
    /// Velvet's records.
    pub fn taskrc(&self) -> String {
        self.taskrc_with(|_| None)
    }

    /// [`taskrc`](Self::taskrc) for a user whose filter for a report is
    /// `existing(<name>)`, or the default when that is `None` (see
    /// [`merged_filter`]).
    pub fn taskrc_with(&self, existing: impl Fn(&str) -> Option<String>) -> String {
        let mut rc = format!(
            "sync.server.url={}\nsync.server.client_id={}\nsync.encryption_secret={}\nuda.velvet_kind.type=string\nuda.velvet_kind.label=Velvet\nuda.velvet_name.type=string\nuda.velvet_name.label=Velvet list\nuda.velvet_nag.type=numeric\nuda.velvet_nag.label=Keep reminding\n",
            self.server_url, self.client_id, self.encryption_secret,
        );
        for (report, default) in REPORT_FILTERS {
            let filter = existing(report).unwrap_or_else(|| default.to_string());
            rc.push_str(&format!(
                "report.{report}.filter={}\n",
                merged_filter(&filter)
            ));
        }
        rc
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

    /// The lines after the three sync settings for a user with no report
    /// filters of their own, or no `task` to ask.
    const HIDING: &str = "uda.velvet_kind.type=string
uda.velvet_kind.label=Velvet
uda.velvet_name.type=string
uda.velvet_name.label=Velvet list
uda.velvet_nag.type=numeric
uda.velvet_nag.label=Keep reminding
report.active.filter=(+PENDING -WAITING +ACTIVE) velvet_kind.none:
report.all.filter=velvet_kind.none:
report.blocked.filter=(+PENDING -WAITING +BLOCKED) velvet_kind.none:
report.blocking.filter=(+PENDING -WAITING +BLOCKING) velvet_kind.none:
report.completed.filter=(status:completed -WAITING) velvet_kind.none:
report.list.filter=(+PENDING -WAITING) velvet_kind.none:
report.long.filter=(+PENDING -WAITING) velvet_kind.none:
report.ls.filter=(+PENDING -WAITING) velvet_kind.none:
report.minimal.filter=(+PENDING -WAITING) velvet_kind.none:
report.newest.filter=(+PENDING -WAITING) velvet_kind.none:
report.next.filter=(+PENDING -WAITING limit:page) velvet_kind.none:
report.oldest.filter=(+PENDING -WAITING) velvet_kind.none:
report.overdue.filter=(+PENDING -WAITING +OVERDUE) velvet_kind.none:
report.ready.filter=(+READY) velvet_kind.none:
report.recurring.filter=((+PENDING -WAITING +CHILD) or (status:recurring -WAITING +PARENT)) velvet_kind.none:
report.unblocked.filter=(+PENDING -WAITING -BLOCKED) velvet_kind.none:
report.waiting.filter=(+WAITING) velvet_kind.none:
";

    #[test]
    fn settings_use_the_session_url_and_raw_key() {
        let (s, key) = sample();
        assert_eq!(
            s.taskrc(),
            format!(
                "sync.server.url=https://x.test/sync/s/{TOKEN}/\nsync.server.client_id=c1\nsync.encryption_secret={}\n{HIDING}",
                key.to_raw()
            )
        );
        assert_eq!(s.encryption_secret.len(), 43);
    }

    #[test]
    fn taskrc_includes_hiding_lines() {
        let (s, _) = sample();
        let rc = s.taskrc();
        assert!(rc.ends_with(HIDING), "{rc}");
        // The user's own filters are kept; a report `task` doesn't answer
        // for gets Taskwarrior's default.
        let merged = s.taskrc_with(|report| match report {
            "all" => Some("status:pending".into()),
            "next" => Some("+PENDING limit:3".into()),
            _ => None,
        });
        for line in [
            "report.all.filter=(status:pending) velvet_kind.none:",
            "report.next.filter=(+PENDING limit:3) velvet_kind.none:",
            "report.list.filter=(+PENDING -WAITING) velvet_kind.none:",
        ] {
            assert!(merged.contains(&format!("\n{line}\n")), "{merged}");
        }
        // Run again with its own lines in place: nothing changes.
        let again = s.taskrc_with(|report| {
            let prefix = format!("report.{report}.filter=");
            merged
                .lines()
                .find_map(|l| l.strip_prefix(&prefix))
                .map(String::from)
        });
        assert_eq!(again, merged);
    }

    #[test]
    fn merged_filter_with_and_without_existing() {
        assert_eq!(merged_filter(""), "velvet_kind.none:");
        assert_eq!(merged_filter("  \n"), "velvet_kind.none:");
        assert_eq!(
            merged_filter("project:Home or +work\n"),
            "(project:Home or +work) velvet_kind.none:"
        );
        // Running `velvet taskwarrior` again reads back its own line.
        assert_eq!(merged_filter("velvet_kind.none:"), "velvet_kind.none:");
        assert_eq!(
            merged_filter("(+work) velvet_kind.none:"),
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
