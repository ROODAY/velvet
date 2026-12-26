//! A date with a time that falls on local midnight. [`decode_when`] reads that as
//! all-day, as Taskwarrior writes a date without a time that way: without this,
//! 09:00 in Berlin has no time in Los Angeles.
//!
//! So `velvet_allday` of a date with a time holds the `scheduled` it was written
//! with (unix seconds). That counts only while the two are equal: Taskwarrior and
//! older Velvets change `scheduled` and leave it behind. They read it as no day.
//!
//! A workaround until TaskChampion has floating dates (TaskChampion #817). To
//! remove it, delete this file and `store/timed_tests.rs`, then what stops
//! compiling: `record.rs` goes back to `encode_when` and `decode_when`. And the
//! removal of `velvet_allday` in `save_shown` (`store/tasks.rs`). What is stored
//! then counts for nothing.

use crate::keys::{ALLDAY, SCHEDULED, decode_ts, decode_when, encode_when};
use crate::model::When;
use chrono_tz::Tz;
use std::collections::HashMap;

/// [`encode_when`], with the marker.
pub(crate) fn encode(when: &When, tz: Tz) -> (String, Option<String>) {
    let (scheduled, allday) = encode_when(when, tz);
    let allday = allday.unwrap_or_else(|| scheduled.clone());
    (scheduled, Some(allday))
}

/// [`decode_when`], with the marker.
pub(crate) fn decode(scheduled: Option<&str>, allday: Option<&str>, tz: Tz) -> Option<When> {
    if scheduled == allday
        && let Some(at) = scheduled.and_then(decode_ts)
    {
        return Some(When::At(at));
    }
    decode_when(scheduled, allday, tz)
}

/// Moves the marker with the date from `before` to `after`. One that didn't
/// count is dropped, so that the new date can't make it count.
pub(crate) fn follow(before: &HashMap<String, String>, after: &mut HashMap<String, String>) {
    let Some(marker) = before.get(ALLDAY).filter(|m| decode_ts(m).is_some()) else {
        return;
    };
    match after.get(SCHEDULED).cloned() {
        Some(moved) if before.get(SCHEDULED) == Some(marker) => after.insert(ALLDAY.into(), moved),
        _ => after.remove(ALLDAY),
    };
}
