//! TaskChampion key names and value codecs.

use crate::model::{SortMode, When};
use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

pub const DESCRIPTION: &str = "description";
pub const STATUS: &str = "status";
pub const PROJECT: &str = "project";
/// A deadline is 23:59:59 local on its day, with `velvet_deadline` holding the date.
pub const DUE: &str = "due";
pub const SCHEDULED: &str = "scheduled";
pub const END: &str = "end";
pub const ENTRY: &str = "entry";
/// When the record last changed (unix seconds); written with every command.
pub const MODIFIED: &str = "modified";
/// A tag of a task is the key `tag_<name>` ([`crate::tags`]).
pub const TAG_PREFIX: &str = "tag_";
pub const TAG_STARRED: &str = "tag_starred";

pub const DETAILS: &str = "velvet_details";
pub const PARENT: &str = "velvet_parent";
pub const ORDER: &str = "velvet_order";
pub const DEADLINE: &str = "velvet_deadline";
pub const ALLDAY: &str = "velvet_allday";
pub const STARRED_AT: &str = "velvet_starred_at";
pub const COMPLETED_WITH: &str = "velvet_completed_with";
/// On a repeating task that was deleted while open: when. Occurrences after it
/// that another device made before it knew are deleted too.
pub const SERIES_END: &str = "velvet_series_end";
pub const SORT: &str = "velvet_sort";
/// Starred's sort, on the settings record; absent while it is Starred recently.
pub const STARRED_SORT: &str = "velvet_starred_sort";
pub const SCHEMA: &str = "velvet_schema";
/// In the settings record, before each client id that a new key replaced and the
/// one after it ([`crate::restore::renewed`]).
pub const ACCOUNT_PREFIX: &str = "velvet_account_";
pub const MY_TASKS_NAME: &str = "velvet_my_tasks_name";
pub const GOOGLE_ID: &str = "velvet_google_id";
/// "Keep reminding": the minutes between reminders ([`decode_nag`]).
pub const NAG: &str = "velvet_nag";
/// `list` or `settings`; written on list and settings records alongside the
/// status, so a list that Taskwarrior completed or deleted is still recognised.
pub const KIND: &str = "velvet_kind";
pub const KIND_LIST: &str = "list";
pub const KIND_SETTINGS: &str = "settings";
/// A list record's name (its `description` is `Velvet list: <name>`).
pub const LIST_NAME: &str = "velvet_name";

/// Taskwarrior's own keys that Velvet reads or writes for waiting and repeats.
pub const WAIT: &str = "wait";
pub const START: &str = "start";
pub const PRIORITY: &str = "priority";
/// Taskwarrior's dependency keys: `depends` lists the uuids, `dep_<uuid>` marks each.
pub const DEPENDS: &str = "depends";
pub const DEP_PREFIX: &str = "dep_";
pub const ITER: &str = "iter";
pub const ITER_TYPE: &str = "iter_type";
pub const ITER_COUNT: &str = "iter_count";
pub const STATUS_ITERATIVE: &str = "iterative";
/// The `iter_type` Velvet writes: each instance is due a step after the last one's due date.
pub const ITER_TYPE_FIXED_PLUS: &str = "fixed+";
/// UUIDv5 namespace for the id of an iterative task's successor.
pub const ITERATIVE_NAMESPACE: Uuid = Uuid::from_u128(0x6ab813ab_3ff5_56f4_820e_31ada24844af);

/// The schema version Velvet reads and writes.
pub const SCHEMA_VERSION: u32 = 3;

/// The description prefix of a list record.
pub const LIST_DESCRIPTION_PREFIX: &str = "Velvet list: ";
/// The description of the settings record.
pub const SETTINGS_DESCRIPTION: &str = "Velvet settings";

/// The schema 2 key names, from before the rename. Only the migration reads them.
pub(crate) mod legacy {
    pub const DETAILS: &str = "prio.details";
    pub const PARENT: &str = "prio.parent";
    pub const ORDER: &str = "prio.order";
    pub const DEADLINE: &str = "prio.deadline";
    pub const ALLDAY: &str = "prio.allday";
    pub const STARRED_AT: &str = "prio.starred_at";
    pub const PREV: &str = "prio.prev";
    pub const AUTO_DELETED: &str = "prio.auto_deleted";
    pub const COMPLETED_WITH: &str = "prio.completed_with";
    pub const REPEAT: &str = "prio.repeat";
    pub const REPEAT_COUNT: &str = "prio.repeat_count";
    pub const SORT: &str = "prio.sort";
    pub const SCHEMA: &str = "prio.schema";
    pub const MY_TASKS_NAME: &str = "prio.my_tasks_name";
    pub const GOOGLE_ID: &str = "prio.google_id";
    pub const KIND: &str = "prio.kind";
    pub const KIND_META: &str = "meta";

    /// Every legacy key. A record holding any of them has not been migrated yet.
    pub const ALL: [&str; 16] = [
        DETAILS,
        PARENT,
        ORDER,
        DEADLINE,
        ALLDAY,
        STARRED_AT,
        PREV,
        AUTO_DELETED,
        COMPLETED_WITH,
        REPEAT,
        REPEAT_COUNT,
        SORT,
        SCHEMA,
        MY_TASKS_NAME,
        GOOGLE_ID,
        KIND,
    ];
}

pub const STATUS_LIST: &str = "prio-list";
pub const STATUS_META: &str = "prio-meta";

/// `Uuid::new_v5(&Uuid::NAMESPACE_URL, b"https://prio.app/ns")`
pub const VELVET_NAMESPACE: Uuid = Uuid::from_u128(0x850280c8cbda5db3a354716f3e0ee7d5);
/// `Uuid::new_v5(&VELVET_NAMESPACE, b"meta")`
pub const META_UUID: Uuid = Uuid::from_u128(0x541ba0fa68a3541e86510ff9a98bcca1);

/// The shortest and longest times between reminders, in minutes.
pub const NAG_MIN: u32 = 5;
pub const NAG_MAX: u32 = 24 * 60;

pub fn valid_nag(minutes: u32) -> bool {
    (NAG_MIN..=NAG_MAX).contains(&minutes)
}

/// Whole minutes in range; anything else counts as off.
/// Read as a decimal, as Taskwarrior may write a number with a fraction.
pub fn decode_nag(s: &str) -> Option<u32> {
    let n = s.trim().parse::<f64>().ok()?;
    // Out of range (or NaN) becomes a number that isn't valid either.
    (n.fract() == 0.0)
        .then_some(n as u32)
        .filter(|m| valid_nag(*m))
}

/// Unix seconds as a decimal string (TaskChampion's timestamp format).
pub fn encode_ts(t: DateTime<Utc>) -> String {
    t.timestamp().to_string()
}

pub fn decode_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(s.trim().parse::<i64>().ok()?, 0)
}

/// Date-only `scheduled` is local midnight on the day, with `velvet_allday` holding
/// the `YYYY-MM-DD` date. If midnight does not exist that day (a DST gap at 00:00)
/// the first valid instant of the day is used.
pub fn encode_when(when: &When, tz: Tz) -> (String, Option<String>) {
    match when {
        When::At(t) => (encode_ts(*t), None),
        When::AllDay(d) => (
            encode_ts(local_midnight(*d, tz)),
            Some(d.format("%Y-%m-%d").to_string()),
        ),
    }
}

/// `scheduled` is the authority: a day key counts only while it agrees with the
/// timestamp in some offset. Otherwise a bare local midnight is date-only and
/// anything else is timed.
///
/// A timestamp at exactly local midnight is that local day, whatever the key
/// says: a client that shifts the date without knowing the key (Taskwarrior
/// spawning or moving a repeat) leaves it a step behind, and in UTC+12 to +14
/// the stale key can still agree with the new midnight in some offset.
pub fn decode_when(scheduled: Option<&str>, allday: Option<&str>, tz: Tz) -> Option<When> {
    let key = allday.and_then(|a| NaiveDate::parse_from_str(a.trim(), "%Y-%m-%d").ok());
    let Some(ts) = scheduled.and_then(decode_ts) else {
        return key.map(When::AllDay);
    };
    let local = ts.with_timezone(&tz).date_naive();
    if local_midnight(local, tz) == ts {
        return Some(When::AllDay(local));
    }
    if let Some(d) = key
        && day_agrees(ts, d, midnight())
    {
        return Some(When::AllDay(d));
    }
    Some(When::At(ts))
}

/// Returns `(due, velvet_deadline)`: `due` is 23:59:59 local on `d` in `tz`;
/// `velvet_deadline` is the `YYYY-MM-DD` date.
pub fn encode_deadline(d: NaiveDate, tz: Tz) -> (String, String) {
    (
        encode_ts(local_eod(d, tz)),
        d.format("%Y-%m-%d").to_string(),
    )
}

/// `due` is the authority: the day key counts only while it agrees with `due` at
/// 23:59:59 in some offset; otherwise the deadline is the local day of `due` in `tz`
/// (which covers a bare end-of-day `due` and a timed one). A `due` at exactly
/// 23:59:59 local is that local day, whatever the key says (see
/// [`decode_when`]).
pub fn decode_deadline(due: Option<&str>, deadline: Option<&str>, tz: Tz) -> Option<NaiveDate> {
    let key = deadline.and_then(|a| NaiveDate::parse_from_str(a.trim(), "%Y-%m-%d").ok());
    let Some(ts) = due.and_then(decode_ts) else {
        return key;
    };
    let local = ts.with_timezone(&tz).date_naive();
    if local_eod(local, tz) == ts {
        return Some(local);
    }
    if let Some(d) = key
        && day_agrees(ts, d, eod())
    {
        return Some(d);
    }
    Some(local)
}

fn midnight() -> NaiveTime {
    NaiveTime::from_hms_opt(0, 0, 0).expect("00:00:00 is valid")
}

fn eod() -> NaiveTime {
    NaiveTime::from_hms_opt(23, 59, 59).expect("23:59:59 is valid")
}

/// True if `ts` is `day` at `local` in some UTC offset from -12:00 to +14:00
/// (15-minute steps cover every real zone).
pub(crate) fn day_agrees(ts: DateTime<Utc>, day: NaiveDate, local: NaiveTime) -> bool {
    let naive = day.and_time(local).and_utc();
    (-12 * 4..=14 * 4).any(|q| naive - Duration::minutes(q * 15) == ts)
}

pub(crate) fn local_midnight(d: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let mid = d.and_time(midnight());
    match tz.from_local_datetime(&mid) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(t, _) => t.with_timezone(&Utc),
        // A DST gap at 00:00: the first valid instant of the day.
        LocalResult::None => (1..24 * 60)
            .find_map(
                |m| match tz.from_local_datetime(&(mid + Duration::minutes(m))) {
                    LocalResult::Single(t) => Some(t.with_timezone(&Utc)),
                    LocalResult::Ambiguous(t, _) => Some(t.with_timezone(&Utc)),
                    LocalResult::None => None,
                },
            )
            .unwrap_or_else(|| mid.and_utc()),
    }
}

pub(crate) fn local_eod(d: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let eod = d.and_time(eod());
    match tz.from_local_datetime(&eod) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(t, _) => t.with_timezone(&Utc),
        LocalResult::None => eod.and_utc(),
    }
}

impl SortMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            SortMode::MyOrder => "my_order",
            SortMode::Date => "date",
            SortMode::Deadline => "deadline",
            SortMode::StarredRecently => "starred_recently",
            SortMode::Title => "title",
            SortMode::Priority => "priority",
        }
    }

    /// Unknown values parse to `MyOrder`.
    pub fn parse(s: &str) -> SortMode {
        match s {
            "date" => SortMode::Date,
            "deadline" => SortMode::Deadline,
            "title" => SortMode::Title,
            "priority" => SortMode::Priority,
            "starred_recently" => SortMode::StarredRecently,
            _ => SortMode::MyOrder,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const LA: Tz = chrono_tz::America::Los_Angeles;
    const TOKYO: Tz = chrono_tz::Asia::Tokyo;

    fn mar8() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()
    }

    #[test]
    fn nag_reads_whole_minutes_in_range() {
        // Taskwarrior may write a number with decimals.
        for (s, want) in [
            ("15", Some(15)),
            (" 60 ", Some(60)),
            ("15.0", Some(15)),
            ("15.000000", Some(15)),
            ("5", Some(5)),
            ("1440", Some(1440)),
            ("4", None),
            ("1441", None),
            ("0", None),
            ("-15", None),
            ("15.5", None),
            ("NaN", None),
            ("inf", None),
            ("1e99", None),
            ("", None),
            ("often", None),
        ] {
            assert_eq!(decode_nag(s), want, "{s:?}");
        }
    }

    #[test]
    fn when_roundtrip_scheduled() {
        let (s, ad) = encode_when(&When::AllDay(mar8()), LA);
        assert_eq!(
            s,
            Utc.with_ymd_and_hms(2026, 3, 8, 8, 0, 0)
                .unwrap()
                .timestamp()
                .to_string()
        );
        assert_eq!(ad.as_deref(), Some("2026-03-08"));
        let other = encode_ts(Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap());
        // A timestamp that no longer agrees with the day key wins.
        assert_eq!(
            decode_when(Some(&other), ad.as_deref(), LA),
            Some(When::At(decode_ts(&other).unwrap()))
        );
        let t = Utc.with_ymd_and_hms(2026, 5, 1, 13, 45, 10).unwrap();
        let (s, ad) = encode_when(&When::At(t), LA);
        assert_eq!(decode_when(Some(&s), ad.as_deref(), LA), Some(When::At(t)));
    }

    #[test]
    fn allday_roundtrip_uses_local_midnight() {
        let (s, ad) = encode_when(&When::AllDay(mar8()), LA);
        assert_eq!(ad.as_deref(), Some("2026-03-08"));
        assert_eq!(
            decode_ts(&s).unwrap(),
            Utc.with_ymd_and_hms(2026, 3, 8, 8, 0, 0).unwrap()
        );
        assert_eq!(
            decode_when(Some(&s), ad.as_deref(), LA),
            Some(When::AllDay(mar8()))
        );
    }

    #[test]
    fn allday_survives_tz_change() {
        let (s, ad) = encode_when(&When::AllDay(mar8()), LA);
        assert_eq!(
            decode_when(Some(&s), ad.as_deref(), TOKYO),
            Some(When::AllDay(mar8()))
        );
        let (s, ad) = encode_when(&When::AllDay(mar8()), TOKYO);
        assert_eq!(
            decode_when(Some(&s), ad.as_deref(), LA),
            Some(When::AllDay(mar8()))
        );
    }

    #[test]
    fn allday_value_counts_only_while_it_agrees() {
        let other_day = encode_ts(Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap());
        let same_day = encode_ts(Utc.with_ymd_and_hms(2026, 3, 8, 8, 0, 0).unwrap());
        assert_eq!(
            decode_when(Some(&same_day), Some("2026-03-08"), TOKYO),
            Some(When::AllDay(mar8()))
        );
        // Unparseable allday falls back to timed.
        let t = Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap();
        assert_eq!(
            decode_when(Some(&other_day), Some("1"), LA),
            Some(When::At(t))
        );
    }

    #[test]
    fn timed_roundtrip_is_instant() {
        let t = Utc.with_ymd_and_hms(2026, 5, 1, 13, 45, 10).unwrap();
        let (s, ad) = encode_when(&When::At(t), LA);
        assert_eq!(ad, None);
        assert_eq!(
            decode_when(Some(&s), ad.as_deref(), TOKYO),
            Some(When::At(t))
        );
    }

    #[test]
    fn frozen_ids_never_change() {
        assert_eq!(
            VELVET_NAMESPACE,
            Uuid::from_u128(0x850280c8cbda5db3a354716f3e0ee7d5)
        );
        assert_eq!(
            META_UUID,
            Uuid::from_u128(0x541ba0fa68a3541e86510ff9a98bcca1)
        );
        assert_eq!(STATUS_LIST, "prio-list");
        assert_eq!(STATUS_META, "prio-meta");
    }

    #[test]
    fn namespace_constants_match_derivation() {
        let ns = Uuid::new_v5(&Uuid::NAMESPACE_URL, b"https://prio.app/ns");
        assert_eq!(VELVET_NAMESPACE, ns, "{:#x}", ns.as_u128());
        let meta = Uuid::new_v5(&ns, b"meta");
        assert_eq!(META_UUID, meta, "{:#x}", meta.as_u128());
    }

    #[test]
    fn ts_roundtrip() {
        let t = Utc.with_ymd_and_hms(2026, 12, 3, 8, 0, 1).unwrap();
        assert_eq!(decode_ts(&encode_ts(t)), Some(t));
        assert_eq!(decode_ts("garbage"), None);
    }

    #[test]
    fn sort_mode_strings() {
        for m in [
            SortMode::MyOrder,
            SortMode::Date,
            SortMode::Deadline,
            SortMode::StarredRecently,
            SortMode::Title,
            SortMode::Priority,
        ] {
            assert_eq!(SortMode::parse(m.as_str()), m);
        }
        assert_eq!(SortMode::parse("???"), SortMode::MyOrder);
    }

    #[test]
    fn malformed_when_is_ignored() {
        assert_eq!(decode_when(Some("x"), Some("bad"), LA), None);
        assert_eq!(decode_when(None, Some("1"), LA), None);
    }

    #[test]
    fn deadline_mirror_end_of_day() {
        let (due, dl) = encode_deadline(mar8(), LA);
        assert_eq!(
            decode_ts(&due).unwrap(),
            DateTime::parse_from_rfc3339("2026-03-08T23:59:59-07:00")
                .unwrap()
                .with_timezone(&Utc)
        );
        assert_eq!(dl, "2026-03-08");
        assert_eq!(decode_deadline(Some(&due), Some(&dl), LA), Some(mar8()));
        assert_eq!(decode_deadline(None, Some("bad"), LA), None);
        assert_eq!(decode_deadline(None, None, LA), None);
    }

    const NY: Tz = chrono_tz::America::New_York;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn local_ts(tz: Tz, y: i32, mo: u32, da: u32, h: u32, mi: u32, s: u32) -> String {
        let t = tz.with_ymd_and_hms(y, mo, da, h, mi, s).unwrap();
        encode_ts(t.with_timezone(&Utc))
    }

    #[test]
    fn date_only_is_local_midnight() {
        let (s, ad) = encode_when(&When::AllDay(d(2026, 1, 20)), NY);
        assert_eq!(s, "1768885200");
        assert_eq!(ad.as_deref(), Some("2026-01-20"));
    }

    #[test]
    fn allday_kept_when_written_elsewhere() {
        let s = local_ts(TOKYO, 2026, 1, 20, 0, 0, 0);
        assert_eq!(
            decode_when(Some(&s), Some("2026-01-20"), NY),
            Some(When::AllDay(d(2026, 1, 20)))
        );
    }

    #[test]
    fn taskwarrior_moved_date_wins() {
        let s = local_ts(NY, 2026, 1, 25, 0, 0, 0);
        assert_eq!(
            decode_when(Some(&s), Some("2026-01-20"), NY),
            Some(When::AllDay(d(2026, 1, 25)))
        );
    }

    #[test]
    fn bare_local_midnight_is_date_only() {
        let s = local_ts(NY, 2026, 2, 1, 0, 0, 0);
        assert_eq!(
            decode_when(Some(&s), None, NY),
            Some(When::AllDay(d(2026, 2, 1)))
        );
    }

    #[test]
    fn bare_other_time_is_timed() {
        let s = local_ts(NY, 2026, 2, 1, 9, 30, 0);
        assert_eq!(
            decode_when(Some(&s), None, NY),
            Some(When::At(decode_ts(&s).unwrap()))
        );
    }

    #[test]
    fn deadline_from_taskwarrior_eod() {
        let due = local_ts(NY, 2026, 3, 5, 23, 59, 59);
        assert_eq!(decode_deadline(Some(&due), None, NY), Some(d(2026, 3, 5)));
    }

    #[test]
    fn deadline_timed_due_shows_local_day() {
        let due = local_ts(NY, 2026, 3, 5, 15, 0, 0);
        assert_eq!(decode_deadline(Some(&due), None, NY), Some(d(2026, 3, 5)));
    }

    #[test]
    fn deadline_key_disagrees_due_wins() {
        let due = local_ts(NY, 2026, 3, 9, 23, 59, 59);
        assert_eq!(
            decode_deadline(Some(&due), Some("2026-03-05"), NY),
            Some(d(2026, 3, 9))
        );
    }

    #[test]
    fn deadline_key_kept_when_written_elsewhere() {
        let due = local_ts(TOKYO, 2026, 3, 5, 23, 59, 59);
        assert_eq!(
            decode_deadline(Some(&due), Some("2026-03-05"), NY),
            Some(d(2026, 3, 5))
        );
    }

    const AUCKLAND: Tz = chrono_tz::Pacific::Auckland;

    /// A successor spawned by a plain TaskChampion client (Taskwarrior, or an
    /// older Velvet) keeps the day key it copied, one step behind its dates.
    /// In UTC+12 to +14 the new local midnight still "agrees" with that day in
    /// some offset; local midnight here must win.
    #[test]
    fn local_midnight_beats_a_copied_day_key_in_auckland() {
        let s = local_ts(AUCKLAND, 2099, 1, 6, 0, 0, 0);
        assert!(day_agrees(
            decode_ts(&s).unwrap(),
            d(2099, 1, 5),
            midnight()
        ));
        assert_eq!(
            decode_when(Some(&s), Some("2099-01-05"), AUCKLAND),
            Some(When::AllDay(d(2099, 1, 6)))
        );
        let due = local_ts(AUCKLAND, 2099, 1, 6, 23, 59, 59);
        assert_eq!(
            decode_deadline(Some(&due), Some("2099-01-05"), AUCKLAND),
            Some(d(2099, 1, 6))
        );
        // The matching key still reads as itself.
        assert_eq!(
            decode_when(Some(&s), Some("2099-01-06"), AUCKLAND),
            Some(When::AllDay(d(2099, 1, 6)))
        );
    }

    #[test]
    fn local_midnight_beats_a_copied_day_key_in_new_york() {
        let s = local_ts(NY, 2099, 1, 6, 0, 0, 0);
        assert_eq!(
            decode_when(Some(&s), Some("2099-01-05"), NY),
            Some(When::AllDay(d(2099, 1, 6)))
        );
        let due = local_ts(NY, 2099, 1, 6, 23, 59, 59);
        assert_eq!(
            decode_deadline(Some(&due), Some("2099-01-05"), NY),
            Some(d(2099, 1, 6))
        );
    }

    /// The day key still wins where the timestamp is not this device's
    /// midnight: a date written at midnight in another zone, and schema 2's
    /// noon (read before the migration moves it).
    #[test]
    fn day_key_still_wins_off_local_midnight() {
        let tokyo = local_ts(TOKYO, 2099, 1, 6, 0, 0, 0);
        assert_eq!(
            decode_when(Some(&tokyo), Some("2099-01-06"), AUCKLAND),
            Some(When::AllDay(d(2099, 1, 6)))
        );
        let auckland = local_ts(AUCKLAND, 2099, 1, 6, 0, 0, 0);
        assert_eq!(
            decode_when(Some(&auckland), Some("2099-01-06"), NY),
            Some(When::AllDay(d(2099, 1, 6)))
        );
        let noon = local_ts(NY, 2026, 1, 20, 12, 0, 0);
        assert_eq!(
            decode_when(Some(&noon), Some("2026-01-20"), NY),
            Some(When::At(decode_ts(&noon).unwrap()))
        );
        let eod_tokyo = local_ts(TOKYO, 2099, 3, 5, 23, 59, 59);
        assert_eq!(
            decode_deadline(Some(&eod_tokyo), Some("2099-03-05"), AUCKLAND),
            Some(d(2099, 3, 5))
        );
    }

    /// `day_agrees` accepts exactly the offsets -12:00 to +14:00, in
    /// 15-minute steps.
    #[test]
    fn day_agrees_bounds() {
        let day = d(2099, 1, 5);
        let at = |minutes_east: i64, local: NaiveTime| {
            day.and_time(local).and_utc() - Duration::minutes(minutes_east)
        };
        for (local, name) in [(midnight(), "00:00"), (eod(), "23:59:59")] {
            for (minutes_east, agrees) in [
                (0, true),
                (-12 * 60, true),
                (-12 * 60 - 15, false),
                (14 * 60, true),
                (14 * 60 + 15, false),
                (5 * 60 + 45, true),
                (5 * 60 + 30, true),
                (5 * 60 + 50, false),
                (-(9 * 60 + 30), true),
                (-1, false),
            ] {
                assert_eq!(
                    day_agrees(at(minutes_east, local), day, local),
                    agrees,
                    "{name} at {minutes_east} minutes east"
                );
            }
        }
        // Another day never agrees, at any offset.
        assert!(!day_agrees(at(0, midnight()), d(2099, 1, 7), midnight()));
    }

    #[test]
    fn midnight_in_a_dst_gap_is_the_first_valid_instant() {
        // Cuba springs forward at 00:00 on 2026-03-08, so local midnight does not exist.
        let havana = chrono_tz::America::Havana;
        let day = d(2026, 3, 8);
        let mid = day.and_hms_opt(0, 0, 0).unwrap();
        assert!(matches!(
            havana.from_local_datetime(&mid),
            LocalResult::None
        ));
        let (s, ad) = encode_when(&When::AllDay(day), havana);
        // 01:00 CDT (UTC-4) is the first valid instant.
        assert_eq!(s, "1772946000");
        assert_eq!(
            decode_ts(&s).unwrap().to_rfc3339(),
            "2026-03-08T05:00:00+00:00"
        );
        let ts = decode_ts(&s).unwrap();
        assert!(day_agrees(
            ts,
            day,
            NaiveTime::from_hms_opt(0, 0, 0).unwrap()
        ));
        assert_eq!(
            decode_when(Some(&s), ad.as_deref(), havana),
            Some(When::AllDay(day))
        );
        assert_eq!(decode_when(Some(&s), None, havana), Some(When::AllDay(day)));
    }
}
