//! Tags: Taskwarrior's, one key `tag_<name>` on the task for each. Velvet
//! writes only those keys, never Taskwarrior's `tags` attribute.
//! `tag_starred` is the star, so it is never shown as a tag.

use crate::error::{Result, VelvetError};
use crate::keys::{TAG_PREFIX, TAG_STARRED};
use crate::search::fold;
use std::cmp::Ordering;

/// What a tag can't start with, besides a digit (TaskChampion's rule).
const NOT_FIRST: &str = "+-*/()<>^!%=~";

/// The key that holds the tag `name`.
pub fn tag_key(name: &str) -> String {
    format!("{TAG_PREFIX}{name}")
}

/// The tag that `key` holds; `None` for the star and for any other key.
pub fn tag_name(key: &str) -> Option<&str> {
    key.strip_prefix(TAG_PREFIX)
        .filter(|name| !name.is_empty() && key != TAG_STARRED)
}

/// Checks the name of a new tag and returns the name to store: without the
/// spaces around it and a `#` in front. The rules are the ones that both
/// Taskwarrior and TaskChampion accept, and no commas.
pub fn check_tag(name: &str) -> Result<String> {
    let name = name.trim().trim_start_matches('#');
    let refuse = |why: &str| Err(VelvetError::InvalidInput(why.to_string()));
    let Some(first) = name.chars().next() else {
        return refuse("the tag is empty");
    };
    if name.chars().any(char::is_whitespace) {
        return refuse("a tag can't have spaces");
    }
    if name.contains(',') {
        return refuse("a tag can't have commas");
    }
    if name.chars().skip(1).any(|c| c == ':') {
        return refuse("a tag can't have a colon");
    }
    if first.is_ascii_digit() || NOT_FIRST.contains(first) {
        return Err(VelvetError::InvalidInput(format!(
            "a tag can't start with {first}"
        )));
    }
    if name.chars().all(|c| c.is_ascii_uppercase()) {
        return refuse("a tag can't be all capitals: Taskwarrior reserves those");
    }
    if tag_key(name) == TAG_STARRED {
        return refuse("starred is the star, not a tag");
    }
    Ok(name.to_string())
}

/// Alphabetical, whatever the case and accents; names that differ only in
/// those have an order too.
pub(crate) fn alphabetical(a: &str, b: &str) -> Ordering {
    fold(a).cmp(&fold(b)).then_with(|| a.cmp(b))
}

/// Adds `new` to a task's `tags`. One that is there already is left alone,
/// even if its name breaks the rules.
pub(crate) fn add_tags(tags: &mut Vec<String>, new: Vec<String>) -> Result<()> {
    for tag in new {
        if tags.contains(&tag) {
            continue;
        }
        let tag = check_tag(&tag)?;
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags.sort_by(|a, b| alphabetical(a, b));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_taskwarriors_rules() {
        for (typed, stored) in [
            ("errand", "errand"),
            ("  #errand ", "errand"),
            ("Home", "Home"),
            ("TO-DO", "TO-DO"),
            ("a1", "a1"),
            ("école", "école"),
            ("买", "买"),
            ("a+b", "a+b"),
            ("next", "next"),
            ("Starred", "Starred"),
        ] {
            assert_eq!(check_tag(typed).as_deref(), Ok(stored), "{typed:?}");
            stored.parse::<taskchampion::Tag>().unwrap();
        }
        for typed in [
            "",
            " ",
            "#",
            "two words",
            "a\tb",
            "a,b",
            ",",
            "a:b",
            "1st",
            "+a",
            "-a",
            "*a",
            "/a",
            "(a",
            ")a",
            "<a",
            ">a",
            "^a",
            "!a",
            "%a",
            "=a",
            "~a",
            "OVERDUE",
            "TODO",
            "A",
            "starred",
            "#starred",
        ] {
            let refused = matches!(check_tag(typed), Err(VelvetError::InvalidInput(_)));
            assert!(refused, "{typed:?}");
        }
    }

    #[test]
    fn the_star_is_not_a_tag() {
        assert_eq!(tag_name("tag_errand"), Some("errand"));
        for key in ["tag_starred", "tag_", "tags", "project"] {
            assert_eq!(tag_name(key), None, "{key}");
        }
    }
}
