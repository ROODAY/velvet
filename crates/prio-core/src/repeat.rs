//! Repeat rules: RRULE text mapping and DST-correct next occurrence.

use crate::error::{PrioError, Result};
use crate::model::*;
use chrono::{NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use chrono_tz::Tz;
use rrule::RRuleSet;

fn bad(msg: impl Into<String>) -> PrioError {
    PrioError::InvalidInput(msg.into())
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

    /// RRULE text. `UNTIL` is written as the end date at 23:59:59 with a `Z`
    /// suffix for storage; `next_when` re-derives the true UTC instant from the
    /// date and the user's timezone.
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
            RepeatEnd::On(d) => s.push_str(&format!(";UNTIL={}T235959Z", d.format("%Y%m%d"))),
            RepeatEnd::After(n) => s.push_str(&format!(";COUNT={n}")),
        }
        s.push_str(";WKST=MO");
        s
    }

    pub fn from_rrule(s: &str) -> Result<RepeatRule> {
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
                "UNTIL" => {
                    let date = v.get(..8).ok_or_else(|| bad("bad UNTIL"))?;
                    end = RepeatEnd::On(
                        NaiveDate::parse_from_str(date, "%Y%m%d").map_err(|_| bad("bad UNTIL"))?,
                    );
                }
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

fn local_noon() -> NaiveTime {
    NaiveTime::from_hms_opt(12, 0, 0).expect("valid time")
}

/// The next occurrence strictly after `current`, keeping local wall-clock time
/// in `tz`. `repeat_count` is the 1-based index of the current occurrence.
pub fn next_when(rule: &RepeatRule, current: &When, repeat_count: u32, tz: Tz) -> Option<When> {
    if rule.validate().is_err() {
        return None;
    }
    if let RepeatEnd::After(n) = rule.end
        && repeat_count >= n
    {
        return None;
    }
    let start = match current {
        When::AllDay(d) => d.and_time(local_noon()),
        When::At(t) => t.with_timezone(&tz).naive_local(),
    };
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
        "DTSTART;TZID={}:{}\nRRULE:{}",
        tz.name(),
        start.format("%Y%m%dT%H%M%S"),
        body
    );
    let set: RRuleSet = text.parse().ok()?;
    let found = set
        .all(3)
        .dates
        .into_iter()
        .find(|o| o.naive_local() > start)?;
    Some(match current {
        When::AllDay(_) => When::AllDay(found.date_naive()),
        When::At(_) => When::At(found.with_timezone(&Utc)),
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
            assert_eq!(RepeatRule::from_rrule(&text).unwrap(), r, "{text}");
        }
        assert_eq!(
            weekly_mo_we().to_rrule(),
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;WKST=MO"
        );
    }

    #[test]
    fn weekly_two_days_across_dst() {
        let cur = LA.with_ymd_and_hms_helper(2026, 3, 4, 9);
        assert_eq!(cur.to_rfc3339(), "2026-03-04T17:00:00+00:00");
        let next = next_when(&weekly_mo_we(), &When::At(cur), 1, LA).unwrap();
        assert_eq!(next, When::At(LA.with_ymd_and_hms_helper(2026, 3, 16, 9)));
        let When::At(t) = next else { panic!() };
        assert_eq!(t.to_rfc3339(), "2026-03-16T16:00:00+00:00");
    }

    trait Helper {
        fn with_ymd_and_hms_helper(&self, y: i32, m: u32, d: u32, h: u32) -> chrono::DateTime<Utc>;
    }
    impl Helper for Tz {
        fn with_ymd_and_hms_helper(&self, y: i32, m: u32, d: u32, h: u32) -> chrono::DateTime<Utc> {
            self.with_ymd_and_hms(y, m, d, h, 0, 0)
                .unwrap()
                .with_timezone(&Utc)
        }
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
    fn validate_rejects() {
        let invalid = |r: RepeatRule| matches!(r.validate(), Err(PrioError::InvalidInput(_)));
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
        for bad in [
            "FREQ=DAILY;BYMONTH=3",
            "FREQ=DAILY;INTERVAL",
            "INTERVAL=2",
            "FREQ=MONTHLY;BYDAY=5TU",
            "FREQ=MONTHLY;BYDAY=\u{e9}a",
            "FREQ=MONTHLY;BYDAY=\u{e9}",
            "BYDAY=\u{e9}a;FREQ=MONTHLY",
        ] {
            assert!(
                matches!(RepeatRule::from_rrule(bad), Err(PrioError::InvalidInput(_))),
                "{bad}"
            );
        }
        let canonical = RepeatRule::from_rrule("FREQ=MONTHLY;BYDAY=2TU").unwrap();
        assert_eq!(
            RepeatRule::from_rrule("BYDAY=2TU;FREQ=MONTHLY").unwrap(),
            canonical
        );
        assert_eq!(
            RepeatRule::from_rrule("BYMONTHDAY=5;FREQ=MONTHLY")
                .unwrap()
                .monthly,
            Some(MonthlyBy::DayOfMonth(5))
        );
        assert_eq!(
            RepeatRule::from_rrule("BYDAY=MO,WE;FREQ=WEEKLY")
                .unwrap()
                .weekdays,
            vec![Weekday::Mon, Weekday::Wed]
        );
    }
}
