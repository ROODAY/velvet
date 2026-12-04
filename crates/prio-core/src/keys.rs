//! TaskChampion key names and value codecs.

use crate::model::{SortMode, When};
use chrono::{DateTime, LocalResult, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use uuid::Uuid;

pub const DESCRIPTION: &str = "description";
pub const STATUS: &str = "status";
pub const PROJECT: &str = "project";
pub const DUE: &str = "due";
pub const SCHEDULED: &str = "scheduled";
pub const END: &str = "end";
pub const ENTRY: &str = "entry";
pub const TAG_STARRED: &str = "tag_starred";

pub const DETAILS: &str = "prio.details";
pub const PARENT: &str = "prio.parent";
pub const ORDER: &str = "prio.order";
pub const ALLDAY: &str = "prio.allday";
pub const STARRED_AT: &str = "prio.starred_at";
pub const COMPLETED_WITH: &str = "prio.completed_with";
pub const REPEAT: &str = "prio.repeat";
pub const REPEAT_COUNT: &str = "prio.repeat_count";
pub const SORT: &str = "prio.sort";
pub const SCHEMA: &str = "prio.schema";
pub const MY_TASKS_NAME: &str = "prio.my_tasks_name";
pub const GOOGLE_ID: &str = "prio.google_id";
/// `list` or `meta`; written on list and meta records alongside the status,
/// so a deleted list is still recognised as a list.
pub const KIND: &str = "prio.kind";
pub const KIND_LIST: &str = "list";
pub const KIND_META: &str = "meta";

pub const STATUS_LIST: &str = "prio-list";
pub const STATUS_META: &str = "prio-meta";

/// `Uuid::new_v5(&Uuid::NAMESPACE_URL, b"https://prio.app/ns")`
pub const PRIO_NAMESPACE: Uuid = Uuid::from_u128(0x850280c8cbda5db3a354716f3e0ee7d5);
/// `Uuid::new_v5(&PRIO_NAMESPACE, b"meta")`
pub const META_UUID: Uuid = Uuid::from_u128(0x541ba0fa68a3541e86510ff9a98bcca1);

/// Unix seconds as a decimal string (TaskChampion's timestamp format).
pub fn encode_ts(t: DateTime<Utc>) -> String {
    t.timestamp().to_string()
}

pub fn decode_ts(s: &str) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(s.trim().parse::<i64>().ok()?, 0)
}

/// All-day dates: `prio.allday` holds the `YYYY-MM-DD` date and is authoritative;
/// `scheduled` is written as 12:00 local in `tz`, for Taskwarrior's benefit.
pub fn encode_when(when: &When, tz: Tz) -> (String, Option<String>) {
    match when {
        When::At(t) => (encode_ts(*t), None),
        When::AllDay(d) => (
            encode_ts(local_noon(*d, tz)),
            Some(d.format("%Y-%m-%d").to_string()),
        ),
    }
}

pub fn decode_when(scheduled: Option<&str>, allday: Option<&str>, _tz: Tz) -> Option<When> {
    if let Some(d) = allday.and_then(|a| NaiveDate::parse_from_str(a.trim(), "%Y-%m-%d").ok()) {
        return Some(When::AllDay(d));
    }
    decode_ts(scheduled?).map(When::At)
}

fn local_noon(d: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let noon = d.and_hms_opt(12, 0, 0).expect("12:00:00 is valid");
    match tz.from_local_datetime(&noon) {
        LocalResult::Single(t) => t.with_timezone(&Utc),
        LocalResult::Ambiguous(t, _) => t.with_timezone(&Utc),
        // Noon never falls in a DST gap in practice; fall back to UTC noon.
        LocalResult::None => noon.and_utc(),
    }
}

impl SortMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            SortMode::MyOrder => "my_order",
            SortMode::Date => "date",
            SortMode::StarredRecently => "starred_recently",
        }
    }

    /// Unknown values parse to `MyOrder`.
    pub fn parse(s: &str) -> SortMode {
        match s {
            "date" => SortMode::Date,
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
    fn when_roundtrip_scheduled() {
        let (s, ad) = encode_when(&When::AllDay(mar8()), LA);
        assert_eq!(
            s,
            Utc.with_ymd_and_hms(2026, 3, 8, 19, 0, 0)
                .unwrap()
                .timestamp()
                .to_string()
        );
        assert_eq!(ad.as_deref(), Some("2026-03-08"));
        let other = encode_ts(Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap());
        assert_eq!(
            decode_when(Some(&other), ad.as_deref(), LA),
            Some(When::AllDay(mar8()))
        );
        let t = Utc.with_ymd_and_hms(2026, 5, 1, 13, 45, 10).unwrap();
        let (s, ad) = encode_when(&When::At(t), LA);
        assert_eq!(decode_when(Some(&s), ad.as_deref(), LA), Some(When::At(t)));
    }

    #[test]
    fn allday_roundtrip_uses_local_noon() {
        let (s, ad) = encode_when(&When::AllDay(mar8()), LA);
        assert_eq!(ad.as_deref(), Some("2026-03-08"));
        assert_eq!(
            decode_ts(&s).unwrap(),
            Utc.with_ymd_and_hms(2026, 3, 8, 19, 0, 0).unwrap()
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
    fn allday_value_is_authoritative() {
        let other_day = encode_ts(Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap());
        assert_eq!(
            decode_when(Some(&other_day), Some("2026-03-08"), LA),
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
    fn namespace_constants_match_derivation() {
        let ns = Uuid::new_v5(&Uuid::NAMESPACE_URL, b"https://prio.app/ns");
        assert_eq!(PRIO_NAMESPACE, ns, "{:#x}", ns.as_u128());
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
        for m in [SortMode::MyOrder, SortMode::Date, SortMode::StarredRecently] {
            assert_eq!(SortMode::parse(m.as_str()), m);
        }
        assert_eq!(SortMode::parse("???"), SortMode::MyOrder);
    }

    #[test]
    fn malformed_due_is_ignored() {
        assert_eq!(decode_when(Some("x"), Some("bad"), LA), None);
        assert_eq!(decode_when(None, Some("1"), LA), None);
    }
}
