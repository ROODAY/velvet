//! Repeat rules: RRULE text mapping and DST-correct next occurrence.

use crate::error::{Result, VelvetError};
use crate::model::*;
use crate::views::local_instant;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use rrule::RRuleSet;
use std::collections::HashSet;

fn bad(msg: impl Into<String>) -> VelvetError {
    VelvetError::InvalidInput(msg.into())
}

fn wd_code(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "MO",
        Weekday::Tue => "TU",
        Weekday::Wed => "WE",
        Weekday::Thu => "TH",
        Weekday::Fri => "FR",
        Weekday::Sat => "SA",
        Weekday::Sun => "SU",
    }
}

fn parse_wd(s: &str) -> Result<Weekday> {
    Ok(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return Err(bad(format!("unknown weekday {s:?}"))),
    })
}

/// The rules a task's schedule must meet to repeat: a valid rule, a date, and no deadline. `add_task` and
/// `update_task` apply it when saving; the web app's repeat dialog asks for it too, so a refusal shows before the save.
pub fn check_schedule(
    rule: &RepeatRule,
    when: Option<&When>,
    deadline: Option<NaiveDate>,
) -> Result<()> {
    rule.validate()?;
    if when.is_none() {
        return Err(bad("a repeating task needs a date"));
    }
    if deadline.is_some() {
        return Err(bad("a repeating task can't have a deadline"));
    }
    Ok(())
}

impl RepeatRule {
    pub fn validate(&self) -> Result<()> {
        if self.interval < 1 {
            return Err(bad("repeat interval must be at least 1"));
        }
        if !self.weekdays.is_empty() && self.freq != Freq::Weekly {
            return Err(bad("weekdays are only valid for weekly repeats"));
        }
        match &self.monthly {
            None => {}
            Some(_) if self.freq != Freq::Monthly => {
                return Err(bad("monthly options require a monthly repeat"));
            }
            Some(MonthlyBy::DayOfMonth(d)) if !(1..=31).contains(d) => {
                return Err(bad("day of month must be 1..=31"));
            }
            Some(MonthlyBy::NthWeekday { n, .. }) if !((1..=4).contains(n) || *n == -1) => {
                return Err(bad("nth weekday must be 1..=4 or -1 (last)"));
            }
            Some(_) => {}
        }
        if self.end == RepeatEnd::After(0) {
            return Err(bad("repeat count must be at least 1"));
        }
        Ok(())
    }

    /// RRULE text. `UNTIL` is the plain end date (local); `next_when` derives
    /// the true UTC instant from it and the user's timezone. Older versions
    /// wrote `YYYYMMDDT235959Z`, which `from_rrule` still reads.
    pub fn to_rrule(&self) -> String {
        let freq = match self.freq {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        };
        let mut s = format!("FREQ={freq};INTERVAL={}", self.interval);
        if !self.weekdays.is_empty() {
            let days: Vec<_> = self.weekdays.iter().map(|w| wd_code(*w)).collect();
            s.push_str(&format!(";BYDAY={}", days.join(",")));
        }
        match &self.monthly {
            Some(MonthlyBy::DayOfMonth(d)) => s.push_str(&format!(";BYMONTHDAY={d}")),
            Some(MonthlyBy::NthWeekday { n, weekday }) => {
                s.push_str(&format!(";BYDAY={n}{}", wd_code(*weekday)))
            }
            None => {}
        }
        match &self.end {
            RepeatEnd::Never => {}
            RepeatEnd::On(d) => s.push_str(&format!(";UNTIL={}", d.format("%Y%m%d"))),
            RepeatEnd::After(n) => s.push_str(&format!(";COUNT={n}")),
        }
        s.push_str(";WKST=MO");
        s
    }

    /// Parses RRULE text, stored or foreign. `UNTIL` is exactly `YYYYMMDD`,
    /// `YYYYMMDDTHHMMSS` (both a local date) or `YYYYMMDDTHHMMSSZ`. A `Z` value
    /// is a UTC instant and becomes the local date in `tz`, except `T235959Z`,
    /// which older Velvet versions wrote as a local-date marker: that keeps its
    /// date. Parts must be unique.
    pub fn from_rrule(s: &str, tz: Tz) -> Result<RepeatRule> {
        let mut seen = HashSet::new();
        let mut freq = None;
        let mut interval = 1u32;
        let mut weekdays = vec![];
        let mut byday = None;
        let mut bymonthday = None;
        let mut monthly = None;
        let mut end = RepeatEnd::Never;
        for part in s.split(';') {
            let (k, v) = part
                .split_once('=')
                .ok_or_else(|| bad(format!("malformed rrule part {part:?}")))?;
            if !seen.insert(k) {
                return Err(bad(format!("duplicate rrule part {k:?}")));
            }
            match k {
                "FREQ" => {
                    freq = Some(match v {
                        "DAILY" => Freq::Daily,
                        "WEEKLY" => Freq::Weekly,
                        "MONTHLY" => Freq::Monthly,
                        "YEARLY" => Freq::Yearly,
                        _ => return Err(bad(format!("unsupported FREQ {v:?}"))),
                    })
                }
                "INTERVAL" => interval = v.parse().map_err(|_| bad("bad INTERVAL"))?,
                "BYDAY" => byday = Some(v),
                "BYMONTHDAY" => bymonthday = Some(v),
                "UNTIL" => end = RepeatEnd::On(parse_until(v, tz)?),
                "COUNT" => end = RepeatEnd::After(v.parse().map_err(|_| bad("bad COUNT"))?),
                "WKST" => {}
                _ => return Err(bad(format!("unsupported rrule key {k:?}"))),
            }
        }
        let freq = freq.ok_or_else(|| bad("missing FREQ"))?;
        if let Some(v) = byday {
            if freq == Freq::Monthly {
                // Single ordinal weekday, e.g. 2TU or -1FR.
                let split = v.len().saturating_sub(2);
                let (n, wd) = v
                    .get(..split)
                    .zip(v.get(split..))
                    .ok_or_else(|| bad("bad BYDAY"))?;
                let n: i8 = n.parse().map_err(|_| bad("bad BYDAY ordinal"))?;
                monthly = Some(MonthlyBy::NthWeekday {
                    n,
                    weekday: parse_wd(wd)?,
                });
            } else {
                weekdays = v.split(',').map(parse_wd).collect::<Result<_>>()?;
            }
        }
        if let Some(v) = bymonthday {
            monthly = Some(MonthlyBy::DayOfMonth(
                v.parse().map_err(|_| bad("bad BYMONTHDAY"))?,
            ));
        }
        let rule = RepeatRule {
            freq,
            interval,
            weekdays,
            monthly,
            end,
        };
        rule.validate()?;
        Ok(rule)
    }
}

/// See `RepeatRule::from_rrule`. Anything but the three exact shapes is rejected.
fn parse_until(v: &str, tz: Tz) -> Result<NaiveDate> {
    let err = || bad(format!("bad UNTIL {v:?}"));
    if v.len() == 8 {
        return NaiveDate::parse_from_str(v, "%Y%m%d").map_err(|_| err());
    }
    let (local, utc) = match v.strip_suffix('Z') {
        Some(rest) => (rest, true),
        None => (v, false),
    };
    if local.len() != 15 {
        return Err(err());
    }
    let dt = NaiveDateTime::parse_from_str(local, "%Y%m%dT%H%M%S").map_err(|_| err())?;
    // `T235959Z` is the legacy storage marker for "this local date".
    Ok(
        if utc && dt.time() != NaiveTime::from_hms_opt(23, 59, 59).expect("valid time") {
            dt.and_utc().with_timezone(&tz).date_naive()
        } else {
            dt.date()
        },
    )
}

fn local_noon() -> NaiveTime {
    NaiveTime::from_hms_opt(12, 0, 0).expect("valid time")
}

/// The next occurrence strictly after `current`, keeping local wall-clock time
/// in `tz`. `repeat_count` is the 1-based index of the current occurrence.
///
/// Returns `None` when the rule is invalid, when the series has ended (the
/// COUNT is reached or the next date is past UNTIL), or when the rule text
/// can't be evaluated.
///
/// The dates come from the rule alone; the wall-clock time of a `When::At` is
/// applied afterwards, so a start time inside a DST gap or fold can't break
/// the rule. A time in a gap moves an hour later and a time in a fold takes
/// the earlier instant, as everywhere else (`views::local_instant`). Only the
/// current instant is known, so after a gap the series continues from the
/// shifted time.
pub fn next_when(rule: &RepeatRule, current: &When, repeat_count: u32, tz: Tz) -> Option<When> {
    if rule.validate().is_err() {
        return None;
    }
    if let RepeatEnd::After(n) = rule.end
        && repeat_count >= n
    {
        return None;
    }
    let (start_date, time) = match current {
        When::AllDay(d) => (*d, local_noon()),
        When::At(t) => {
            let local = t.with_timezone(&tz).naive_local();
            (local.date(), local.time())
        }
    };
    let start = start_date.and_time(local_noon());
    // COUNT is tracked by the caller, so strip it; UNTIL gets its true UTC instant.
    let mut body = RepeatRule {
        end: RepeatEnd::Never,
        ..rule.clone()
    }
    .to_rrule();
    if let RepeatEnd::On(d) = &rule.end {
        let eod = d.and_hms_opt(23, 59, 59)?;
        let until = tz.from_local_datetime(&eod).latest()?.with_timezone(&Utc);
        body.push_str(&format!(";UNTIL={}", until.format("%Y%m%dT%H%M%SZ")));
    }
    let text = format!(
        "DTSTART;TZID={}:{}
RRULE:{}",
        tz.name(),
        start.format("%Y%m%dT%H%M%S"),
        body
    );
    let set: RRuleSet = text.parse().ok()?;
    // DTSTART is the first result when it matches the rule, and nothing comes
    // before it, so at most one of the results is not after `start`. Asking for
    // 3 leaves a spare.
    let found = set
        .all(3)
        .dates
        .into_iter()
        .map(|o| o.date_naive())
        .find(|date| *date > start_date)?;
    Some(match current {
        When::AllDay(_) => When::AllDay(found),
        When::At(_) => When::At(local_instant(found, time, tz)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    const LA: Tz = chrono_tz::America::Los_Angeles;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn rule(freq: Freq) -> RepeatRule {
        RepeatRule {
            freq,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEnd::Never,
        }
    }

    fn weekly_mo_we() -> RepeatRule {
        RepeatRule {
            interval: 2,
            weekdays: vec![Weekday::Mon, Weekday::Wed],
            ..rule(Freq::Weekly)
        }
    }

    #[test]
    fn rrule_roundtrip_all_google_options() {
        let rules = vec![
            RepeatRule {
                interval: 3,
                ..rule(Freq::Daily)
            },
            weekly_mo_we(),
            RepeatRule {
                monthly: Some(MonthlyBy::DayOfMonth(31)),
                ..rule(Freq::Monthly)
            },
            RepeatRule {
                monthly: Some(MonthlyBy::NthWeekday {
                    n: 2,
                    weekday: Weekday::Tue,
                }),
                ..rule(Freq::Monthly)
            },
            RepeatRule {
                monthly: Some(MonthlyBy::NthWeekday {
                    n: -1,
                    weekday: Weekday::Fri,
                }),
                ..rule(Freq::Monthly)
            },
            rule(Freq::Yearly),
            RepeatRule {
                end: RepeatEnd::On(d(2026, 6, 30)),
                ..rule(Freq::Daily)
            },
            RepeatRule {
                end: RepeatEnd::After(5),
                ..rule(Freq::Daily)
            },
        ];
        for r in rules {
            let text = r.to_rrule();
            assert!(text.ends_with(";WKST=MO"), "{text}");
            assert_eq!(RepeatRule::from_rrule(&text, LA).unwrap(), r, "{text}");
        }
        assert_eq!(
            weekly_mo_we().to_rrule(),
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;WKST=MO"
        );
    }

    #[test]
    fn weekly_two_days_across_dst() {
        let cur = at(LA, 2026, 3, 4, 9, 0);
        assert_eq!(cur.to_rfc3339(), "2026-03-04T17:00:00+00:00");
        let next = next_when(&weekly_mo_we(), &When::At(cur), 1, LA).unwrap();
        assert_eq!(next, When::At(at(LA, 2026, 3, 16, 9, 0)));
        let When::At(t) = next else { panic!() };
        assert_eq!(t.to_rfc3339(), "2026-03-16T16:00:00+00:00");
    }

    /// The UTC instant of `h:m` local time on the given date in `tz`.
    fn at(tz: Tz, y: i32, m: u32, day: u32, h: u32, min: u32) -> chrono::DateTime<Utc> {
        tz.with_ymd_and_hms(y, m, day, h, min, 0)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn daily_allday_stays_allday() {
        let n = next_when(&rule(Freq::Daily), &When::AllDay(d(2026, 3, 7)), 1, LA);
        assert_eq!(n, Some(When::AllDay(d(2026, 3, 8))));
    }

    #[test]
    fn monthly_nth_weekday() {
        let second_tue = RepeatRule {
            monthly: Some(MonthlyBy::NthWeekday {
                n: 2,
                weekday: Weekday::Tue,
            }),
            ..rule(Freq::Monthly)
        };
        assert_eq!(
            next_when(&second_tue, &When::AllDay(d(2026, 1, 13)), 1, LA),
            Some(When::AllDay(d(2026, 2, 10)))
        );
        let last_fri = RepeatRule {
            monthly: Some(MonthlyBy::NthWeekday {
                n: -1,
                weekday: Weekday::Fri,
            }),
            ..rule(Freq::Monthly)
        };
        assert_eq!(
            next_when(&last_fri, &When::AllDay(d(2026, 1, 30)), 1, LA),
            Some(When::AllDay(d(2026, 2, 27)))
        );
    }

    #[test]
    fn monthly_day31_skips_short_months() {
        let r = RepeatRule {
            monthly: Some(MonthlyBy::DayOfMonth(31)),
            ..rule(Freq::Monthly)
        };
        assert_eq!(
            next_when(&r, &When::AllDay(d(2026, 1, 31)), 1, LA),
            Some(When::AllDay(d(2026, 3, 31)))
        );
    }

    #[test]
    fn count_end() {
        let r = RepeatRule {
            end: RepeatEnd::After(3),
            ..rule(Freq::Daily)
        };
        let cur = When::AllDay(d(2026, 3, 7));
        assert_eq!(next_when(&r, &cur, 3, LA), None);
        assert!(next_when(&r, &cur, 2, LA).is_some());
    }

    #[test]
    fn until_end() {
        let r = RepeatRule {
            end: RepeatEnd::On(d(2026, 3, 10)),
            ..rule(Freq::Daily)
        };
        assert_eq!(next_when(&r, &When::AllDay(d(2026, 3, 10)), 1, LA), None);
        assert_eq!(
            next_when(&r, &When::AllDay(d(2026, 3, 9)), 1, LA),
            Some(When::AllDay(d(2026, 3, 10)))
        );
    }

    #[test]
    fn check_schedule_applies_the_save_rules() {
        let r = rule(Freq::Daily);
        let w = When::AllDay(d(2026, 3, 4));
        assert!(check_schedule(&r, Some(&w), None).is_ok());
        let msg = |res: Result<()>| match res {
            Err(VelvetError::InvalidInput(m)) => m,
            other => panic!("expected InvalidInput, got {other:?}"),
        };
        assert!(msg(check_schedule(&r, None, None)).contains("needs a date"));
        assert!(msg(check_schedule(&r, Some(&w), Some(d(2026, 3, 9)))).contains("deadline"));
        let bad_rule = RepeatRule {
            interval: 0,
            ..rule(Freq::Daily)
        };
        assert!(msg(check_schedule(&bad_rule, Some(&w), None)).contains("interval"));
    }

    #[test]
    fn validate_rejects() {
        let invalid = |r: RepeatRule| matches!(r.validate(), Err(VelvetError::InvalidInput(_)));
        assert!(invalid(RepeatRule {
            interval: 0,
            ..rule(Freq::Daily)
        }));
        assert!(invalid(RepeatRule {
            weekdays: vec![Weekday::Mon],
            ..rule(Freq::Daily)
        }));
        assert!(invalid(RepeatRule {
            monthly: Some(MonthlyBy::NthWeekday {
                n: 5,
                weekday: Weekday::Mon
            }),
            ..rule(Freq::Monthly)
        }));
        // Weekly with no weekdays is allowed (DTSTART weekday).
        assert!(rule(Freq::Weekly).validate().is_ok());
        let n = next_when(&rule(Freq::Weekly), &When::AllDay(d(2026, 3, 4)), 1, LA);
        assert_eq!(n, Some(When::AllDay(d(2026, 3, 11))));
    }

    #[test]
    fn from_rrule_rejects_bad_input_and_ignores_order() {
        for text in [
            "FREQ=DAILY;BYMONTH=3",
            "FREQ=DAILY;INTERVAL",
            "INTERVAL=2",
            "FREQ=MONTHLY;BYDAY=5TU",
            "FREQ=MONTHLY;BYDAY=\u{e9}a",
            "FREQ=MONTHLY;BYDAY=\u{e9}",
            "BYDAY=\u{e9}a;FREQ=MONTHLY",
        ] {
            assert!(
                matches!(
                    RepeatRule::from_rrule(text, LA),
                    Err(VelvetError::InvalidInput(_))
                ),
                "{text}"
            );
        }
        let canonical = RepeatRule::from_rrule("FREQ=MONTHLY;BYDAY=2TU", LA).unwrap();
        assert_eq!(
            RepeatRule::from_rrule("BYDAY=2TU;FREQ=MONTHLY", LA).unwrap(),
            canonical
        );
        assert_eq!(
            RepeatRule::from_rrule("BYMONTHDAY=5;FREQ=MONTHLY", LA)
                .unwrap()
                .monthly,
            Some(MonthlyBy::DayOfMonth(5))
        );
        assert_eq!(
            RepeatRule::from_rrule("BYDAY=MO,WE;FREQ=WEEKLY", LA)
                .unwrap()
                .weekdays,
            vec![Weekday::Mon, Weekday::Wed]
        );
    }

    fn malformed(text: &str) -> bool {
        matches!(
            RepeatRule::from_rrule(text, LA),
            Err(VelvetError::InvalidInput(_))
        )
    }

    #[test]
    fn rrule_duplicate_part_rejected() {
        assert!(malformed("FREQ=DAILY;FREQ=WEEKLY"));
        assert!(malformed("FREQ=DAILY;INTERVAL=2;INTERVAL=3"));
        assert!(malformed("FREQ=DAILY;WKST=MO;WKST=SU"));
    }

    #[test]
    fn rrule_until_trailing_garbage_rejected() {
        assert!(malformed("FREQ=DAILY;UNTIL=20270101xyz"));
        assert!(malformed("FREQ=DAILY;UNTIL=20270101T"));
        assert!(malformed("FREQ=DAILY;UNTIL=20270101T235959ZZ"));
        assert!(malformed("FREQ=DAILY;UNTIL=20270101T2359"));
        for ok in [
            "FREQ=DAILY;UNTIL=20270101",
            "FREQ=DAILY;UNTIL=20270101T000000",
            "FREQ=DAILY;UNTIL=20270101T235959Z",
        ] {
            assert_eq!(
                RepeatRule::from_rrule(ok, LA).unwrap().end,
                RepeatEnd::On(d(2027, 1, 1)),
                "{ok}"
            );
        }
    }

    #[test]
    fn rrule_utc_until_converted_to_local() {
        let parse = |text: &str, tz: Tz| RepeatRule::from_rrule(text, tz).unwrap();
        let last_date = |r: &RepeatRule, tz: Tz, start: NaiveDate| {
            let mut cur = When::AllDay(start);
            let mut last = start;
            for n in 1.. {
                match next_when(r, &cur, n, tz) {
                    Some(When::AllDay(next)) => {
                        last = next;
                        cur = When::AllDay(next);
                    }
                    _ => break,
                }
            }
            last
        };
        let la = parse("FREQ=DAILY;UNTIL=20270102T050000Z", LA);
        assert_eq!(la.end, RepeatEnd::On(d(2027, 1, 1)));
        assert_eq!(last_date(&la, LA, d(2026, 12, 30)), d(2027, 1, 1));

        let nz = chrono_tz::Pacific::Auckland;
        let au = parse("FREQ=DAILY;UNTIL=20270101T120000Z", nz);
        assert_eq!(au.end, RepeatEnd::On(d(2027, 1, 2)));
        assert_eq!(last_date(&au, nz, d(2026, 12, 30)), d(2027, 1, 2));
        // Local (no Z) UNTIL values are taken as the date.
        let local = parse("FREQ=DAILY;UNTIL=20270101T230000", nz);
        assert_eq!(local.end, RepeatEnd::On(d(2027, 1, 1)));
    }

    #[test]
    fn until_written_as_plain_date_and_legacy_marker_read() {
        let r = RepeatRule {
            end: RepeatEnd::On(d(2026, 6, 30)),
            ..rule(Freq::Daily)
        };
        assert_eq!(r.to_rrule(), "FREQ=DAILY;INTERVAL=1;UNTIL=20260630;WKST=MO");
        let nz = chrono_tz::Pacific::Auckland;
        for tz in [LA, nz] {
            assert_eq!(RepeatRule::from_rrule(&r.to_rrule(), tz).unwrap(), r);
            // Legacy storage form keeps its date in any zone.
            let legacy = "FREQ=DAILY;INTERVAL=1;UNTIL=20260630T235959Z;WKST=MO";
            assert_eq!(RepeatRule::from_rrule(legacy, tz).unwrap(), r);
        }
    }

    #[test]
    fn dst_gap_timed_repeat() {
        let ny = chrono_tz::America::New_York;
        let r = rule(Freq::Daily);
        let cur = When::At(at(ny, 2027, 3, 13, 2, 30));
        // 2027-03-14 02:30 does not exist in New York: it moves an hour later,
        // to 03:30 EDT (07:30Z), like `views::local_instant`.
        let next = next_when(&r, &cur, 1, ny);
        assert_eq!(next, Some(When::At(at(ny, 2027, 3, 14, 3, 30))));
        let Some(When::At(t)) = next else { panic!() };
        // Known limitation: only the current instant is stored, so the series
        // carries on from the shifted 03:30 rather than returning to 02:30.
        assert_eq!(
            next_when(&r, &When::At(t), 2, ny),
            Some(When::At(at(ny, 2027, 3, 15, 3, 30)))
        );
    }

    #[test]
    fn dst_ambiguous_timed_repeat() {
        let ny = chrono_tz::America::New_York;
        let r = rule(Freq::Daily);
        // 01:30 on 2027-11-07 happens twice; the earlier (EDT) one is used.
        let cur = When::At(at(ny, 2027, 11, 6, 1, 30));
        let next = next_when(&r, &cur, 1, ny);
        assert_eq!(
            next,
            Some(When::At(
                ny.from_local_datetime(&d(2027, 11, 7).and_hms_opt(1, 30, 0).unwrap())
                    .earliest()
                    .unwrap()
                    .with_timezone(&Utc)
            ))
        );
        let Some(When::At(t)) = next else { panic!() };
        assert_eq!(t.to_rfc3339(), "2027-11-07T05:30:00+00:00");
        let after = next_when(&r, &When::At(t), 2, ny);
        assert_eq!(after, Some(When::At(at(ny, 2027, 11, 8, 1, 30))));
    }

    #[test]
    fn yearly_feb_29() {
        // RFC 5545 skips years without a Feb 29.
        let r = rule(Freq::Yearly);
        assert_eq!(
            next_when(&r, &When::AllDay(d(2028, 2, 29)), 1, LA),
            Some(When::AllDay(d(2032, 2, 29)))
        );
    }

    #[test]
    fn interval_gt_1() {
        let r = RepeatRule {
            interval: 2,
            weekdays: vec![Weekday::Mon, Weekday::Thu],
            ..rule(Freq::Weekly)
        };
        // 2026-03-02 is a Monday.
        let mut cur = d(2026, 3, 2);
        let mut seen = vec![];
        for n in 1..=4 {
            let Some(When::AllDay(next)) = next_when(&r, &When::AllDay(cur), n, LA) else {
                panic!()
            };
            seen.push(next);
            cur = next;
        }
        assert_eq!(
            seen,
            [
                d(2026, 3, 5),
                d(2026, 3, 16),
                d(2026, 3, 19),
                d(2026, 3, 30)
            ]
        );
    }

    #[test]
    fn timed_with_count_and_until() {
        let t0 = at(LA, 2026, 3, 1, 9, 0);
        let counted = RepeatRule {
            end: RepeatEnd::After(3),
            ..rule(Freq::Daily)
        };
        let second = next_when(&counted, &When::At(t0), 1, LA).unwrap();
        assert_eq!(second, When::At(at(LA, 2026, 3, 2, 9, 0)));
        let third = next_when(&counted, &second, 2, LA).unwrap();
        assert_eq!(third, When::At(at(LA, 2026, 3, 3, 9, 0)));
        assert_eq!(next_when(&counted, &third, 3, LA), None);

        let until = RepeatRule {
            end: RepeatEnd::On(d(2026, 3, 2)),
            ..rule(Freq::Daily)
        };
        assert_eq!(
            next_when(&until, &When::At(t0), 1, LA),
            Some(When::At(at(LA, 2026, 3, 2, 9, 0)))
        );
        assert_eq!(next_when(&until, &second, 2, LA), None);
    }
}
