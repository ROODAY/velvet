//! Finding Taskwarrior's taskrc and adding `velvet taskwarrior`'s include
//! line to it.

use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};

/// The comment written above the include line.
pub const INCLUDE_COMMENT: &str = "# Velvet sync (velvet taskwarrior)";

/// Taskwarrior's own order: $TASKRC, else ~/.taskrc, else
/// $XDG_CONFIG_HOME/task/taskrc (XDG default ~/.config). Taskwarrior 3.4.2's
/// `task diag` lists the same three, in this order
/// (docs/testing/taskwarrior-3.4.md). A set (non-empty) $TASKRC is used
/// alone: when that file is missing there is no taskrc, since Taskwarrior
/// reads no other. Otherwise only existing files count. `env` and `home`
/// are injected for tests.
pub fn find_taskrc(env: &dyn Fn(&str) -> Option<String>, home: Option<&Path>) -> Option<PathBuf> {
    let var = |name: &str| {
        env(name)
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
    };
    if let Some(named) = var("TASKRC") {
        return named.is_file().then_some(named);
    }
    let xdg = var("XDG_CONFIG_HOME").or_else(|| home.map(|h| h.join(".config")));
    [
        home.map(|h| h.join(".taskrc")),
        xdg.map(|x| x.join("task").join("taskrc")),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_file())
}

/// `include <absolute path>`.
pub fn include_line(rc_file: &Path) -> String {
    let path = std::path::absolute(rc_file).unwrap_or_else(|_| rc_file.to_path_buf());
    format!("include {}", path.display())
}

/// Whether `taskrc` has `line` on a line of its own, ignoring surrounding
/// whitespace.
pub fn has_include(taskrc: &str, line: &str) -> bool {
    let line = line.trim();
    taskrc.lines().any(|l| l.trim() == line)
}

/// The comment Prio 0.7's `prio taskwarrior` wrote above its include line.
pub const PRIO_INCLUDE_COMMENT: &str = "# Prio sync (prio taskwarrior)";

/// Whether `l` includes Prio 0.7's settings file, `…/prio-cli/taskwarrior.rc`.
/// The upgrade moves that folder to `velvet-cli`, and Taskwarrior refuses to
/// run with an include it can't read.
fn is_prio_include(l: &str) -> bool {
    let Some(path) = l.trim().strip_prefix("include") else {
        return false;
    };
    path.starts_with(char::is_whitespace)
        && path
            .trim()
            .replace('\\', "/")
            .ends_with("/prio-cli/taskwarrior.rc")
}

/// The first line of `taskrc` that includes Prio 0.7's settings file, if any.
pub fn prio_include(taskrc: &str) -> Option<&str> {
    taskrc.lines().map(str::trim).find(|l| is_prio_include(l))
}

/// `taskrc` with `line` on its own line, with [`INCLUDE_COMMENT`] above it.
///
/// It takes the place of Prio 0.7's include line (and of the
/// [`PRIO_INCLUDE_COMMENT`] right above it), or is appended when there is
/// none; any further Prio include goes. When `taskrc` has `line` already,
/// only the Prio lines go. Everything else is kept byte for byte.
pub fn with_include(taskrc: &str, line: &str) -> String {
    let mut placed = has_include(taskrc, line);
    let lines: Vec<&str> = taskrc.split_inclusive('\n').collect();
    let mut out = String::with_capacity(taskrc.len() + line.len() + INCLUDE_COMMENT.len() + 2);
    for (i, l) in lines.iter().enumerate() {
        let body = l.trim_end_matches(['\n', '\r']);
        if body.trim() == PRIO_INCLUDE_COMMENT
            && lines.get(i + 1).is_some_and(|next| is_prio_include(next))
        {
            continue;
        }
        if is_prio_include(body) {
            if !placed {
                let eol = &l[body.len()..];
                out.push_str(INCLUDE_COMMENT);
                out.push_str(if eol.is_empty() { "\n" } else { eol });
                out.push_str(line.trim());
                out.push_str(eol);
                placed = true;
            }
            continue;
        }
        out.push_str(l);
    }
    if !placed {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(INCLUDE_COMMENT);
        out.push('\n');
        out.push_str(line.trim());
        out.push('\n');
    }
    out
}

/// Replaces `path`'s contents with `text`: a temporary file beside it, then
/// renamed over it, so a crash never leaves half a taskrc. A symlinked
/// taskrc (a dotfiles checkout) is written through the link, and the file
/// keeps its permissions.
pub fn replace(path: &Path, text: &str) -> Result<()> {
    let cannot = |e: std::io::Error| anyhow!("cannot write {}: {:?}", path.display(), e.kind());
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    let target = if is_link {
        std::fs::canonicalize(path).map_err(cannot)?
    } else {
        path.to_path_buf()
    };
    let permissions = std::fs::metadata(&target).map_err(cannot)?.permissions();
    let name = target
        .file_name()
        .map_or_else(|| "taskrc".into(), |n| n.to_string_lossy().into_owned());
    let tmp = target.with_file_name(format!(".{name}.velvet-{}.tmp", uuid::Uuid::new_v4()));
    let written = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        std::io::Write::write_all(&mut f, text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::set_permissions(&tmp, permissions)?;
        std::fs::rename(&tmp, &target)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(cannot(e));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_of(vars: &[(&str, &Path)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string_lossy().into_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn find_taskrc_order() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let xdg = t.path().join("xdg");
        std::fs::create_dir_all(home.join(".config/task")).unwrap();
        std::fs::create_dir_all(xdg.join("task")).unwrap();
        let named = t.path().join("named.rc");
        let dot = home.join(".taskrc");
        let xdg_rc = xdg.join("task/taskrc");
        let default_xdg = home.join(".config/task/taskrc");
        let with_xdg = env_of(&[("XDG_CONFIG_HOME", &xdg)]);
        let with_all = env_of(&[("TASKRC", &named), ("XDG_CONFIG_HOME", &xdg)]);
        let no_vars = env_of(&[]);

        // Nothing exists yet.
        assert_eq!(find_taskrc(&with_xdg, Some(&home)), None);
        assert_eq!(find_taskrc(&no_vars, None), None);

        // XDG_CONFIG_HOME, else ~/.config.
        std::fs::write(&default_xdg, "").unwrap();
        assert_eq!(
            find_taskrc(&no_vars, Some(&home)),
            Some(default_xdg.clone())
        );
        assert_eq!(find_taskrc(&with_xdg, Some(&home)), None);
        std::fs::write(&xdg_rc, "").unwrap();
        assert_eq!(find_taskrc(&with_xdg, Some(&home)), Some(xdg_rc.clone()));

        // ~/.taskrc comes before XDG.
        std::fs::write(&dot, "").unwrap();
        assert_eq!(find_taskrc(&with_xdg, Some(&home)), Some(dot.clone()));
        assert_eq!(find_taskrc(&no_vars, Some(&home)), Some(dot.clone()));

        // A set $TASKRC is used alone: missing, there is no taskrc.
        assert_eq!(find_taskrc(&with_all, Some(&home)), None);
        std::fs::write(&named, "").unwrap();
        assert_eq!(find_taskrc(&with_all, Some(&home)), Some(named.clone()));

        // An empty variable is unset.
        let empty = |k: &str| (k == "TASKRC").then(String::new);
        assert_eq!(find_taskrc(&empty, Some(&home)), Some(dot));
    }

    #[test]
    fn include_added_once() {
        let line = "include /a/b.rc";
        assert!(has_include("  include /a/b.rc  ", line));
        assert!(has_include("x=1\n\tinclude /a/b.rc\r\ny=2\n", line));
        assert!(!has_include("# include /a/b.rc", line));
        assert!(!has_include("include /a/b.rc.bak", line));
        assert!(!has_include("", line));

        for before in ["", "x=1\n", "x=1", "x=1\r\n# end  \n\n"] {
            let after = with_include(before, line);
            assert!(after.starts_with(before), "{after:?}");
            assert!(
                after.ends_with(&format!("{INCLUDE_COMMENT}\n{line}\n")),
                "{after:?}"
            );
            assert!(has_include(&after, line));
            // The comment starts a line of its own.
            let rest = &after[before.len()..];
            assert!(
                rest.starts_with(INCLUDE_COMMENT)
                    || rest.starts_with(&format!("\n{INCLUDE_COMMENT}")),
                "{after:?}"
            );
        }
        assert_eq!(
            with_include("x=1", line),
            format!("x=1\n{INCLUDE_COMMENT}\n{line}\n")
        );
    }

    #[test]
    fn prio_include_is_replaced_in_place() {
        let line = "include /home/me/.local/share/velvet-cli/taskwarrior.rc";
        let old = "include /home/me/.local/share/prio-cli/taskwarrior.rc";
        let before = format!("a=1\n{PRIO_INCLUDE_COMMENT}\n{old}\nb=2\n");
        assert_eq!(prio_include(&before), Some(old));
        let after = with_include(&before, line);
        assert_eq!(after, format!("a=1\n{INCLUDE_COMMENT}\n{line}\nb=2\n"));
        assert_eq!(prio_include(&after), None);
        // Again: nothing changes.
        assert_eq!(with_include(&after, line), after);

        // No comment, CRLF, a Windows path, no final newline.
        let win_old = r"include C:\Users\me\AppData\Roaming\prio-cli\taskwarrior.rc";
        let before = format!("a=1\r\n  {win_old}");
        assert_eq!(prio_include(&before), Some(win_old));
        assert_eq!(
            with_include(&before, line),
            format!("a=1\r\n{INCLUDE_COMMENT}\n{line}")
        );

        // Already set up (an earlier run appended the line): the Prio lines go.
        let before = format!("{PRIO_INCLUDE_COMMENT}\n{old}\nx=1\n{INCLUDE_COMMENT}\n{line}\n");
        assert_eq!(
            with_include(&before, line),
            format!("x=1\n{INCLUDE_COMMENT}\n{line}\n")
        );

        // A second Prio include goes too; a lookalike stays.
        let keep = "include /x/prio-cli/taskwarrior.rc.bak\n# include /x/prio-cli/taskwarrior.rc\n";
        let before = format!("{old}\n{keep}{old}\n");
        assert_eq!(
            with_include(&before, line),
            format!("{INCLUDE_COMMENT}\n{line}\n{keep}")
        );
        assert_eq!(prio_include(keep), None);
    }

    #[test]
    fn include_line_is_absolute() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("taskwarrior.rc");
        assert_eq!(include_line(&p), format!("include {}", p.display()));
        let rel = include_line(Path::new("rel/taskwarrior.rc"));
        let path = rel.strip_prefix("include ").unwrap();
        assert!(Path::new(path).is_absolute(), "{rel}");
    }

    #[test]
    fn replace_keeps_the_file_whole() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join(".taskrc");
        std::fs::write(&p, "x=1\n").unwrap();
        replace(&p, "x=1\ny=2\n").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "x=1\ny=2\n");
        let names: Vec<_> = std::fs::read_dir(t.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [".taskrc"], "no temporary file is left");
    }
}
