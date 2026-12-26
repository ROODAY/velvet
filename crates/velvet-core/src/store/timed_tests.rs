//! Dates with a time where they fall on local midnight (`crate::timed`):
//! 09:00 in Berlin is 00:00 in Los Angeles.

use super::restore_tests::{Cloud, task, title};
use crate::model::{Freq, ListKey, NewTask, RepeatEnd, RepeatRule, TaskId, TaskPatch, When};
use crate::record::{Record, parse_record};
use crate::store::{How, Store};
use crate::test_support::mem_store;
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use chrono_tz::America::Los_Angeles as LA;
use chrono_tz::Europe::Berlin;
use chrono_tz::Tz;
use std::collections::HashMap;
use taskchampion::storage::inmemory::InMemoryStorage;
use uuid::Uuid;

type Mem = Store<InMemoryStorage>;

const ALLDAY: &str = "velvet_allday";

fn at(tz: Tz, month: u32, day: u32, hour: u32) -> DateTime<Utc> {
    tz.with_ymd_and_hms(2027, month, day, hour, 0, 0)
        .unwrap()
        .to_utc()
}

/// 09:00 in Berlin on a day in January 2027.
fn nine(day: u32) -> When {
    When::At(at(Berlin, 1, day, 9))
}

fn day(day: u32) -> When {
    When::AllDay(NaiveDate::from_ymd_opt(2027, 1, day).unwrap())
}

fn secs(t: DateTime<Utc>) -> String {
    t.timestamp().to_string()
}

async fn store_at(tz: Tz, now: DateTime<Utc>) -> Mem {
    let mut s = mem_store(tz).await;
    s.set_clock_offset(now - Utc::now());
    s
}

/// A store in Berlin on 4 January 2027.
async fn berlin() -> Mem {
    store_at(Berlin, at(Berlin, 1, 4, 12)).await
}

fn new(when: When, daily: bool) -> NewTask {
    NewTask {
        when: Some(when),
        repeat: daily.then(|| RepeatRule {
            freq: Freq::Daily,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEnd::Never,
        }),
        ..task("t", &ListKey::MyTasks)
    }
}

fn to(when: Option<When>) -> TaskPatch {
    TaskPatch {
        when: Some(when),
        ..TaskPatch::default()
    }
}

fn when(s: &Mem, id: TaskId) -> Option<When> {
    s.index().task(id).unwrap().when.clone()
}

async fn raw(s: &mut Mem, id: TaskId, key: &str) -> Option<String> {
    let data = s.load_data(id.0).await.unwrap().unwrap();
    data.get(key).map(str::to_string)
}

/// Another client's change: exactly these keys.
async fn set(s: &mut Mem, id: TaskId, pairs: &[(&str, Option<&str>)]) {
    let mut ops = s.begin();
    let mut data = s.load_data(id.0).await.unwrap().unwrap();
    for (k, v) in pairs {
        data.update(*k, v.map(str::to_string), &mut ops);
    }
    s.commit(ops).await.unwrap();
}

/// A task as stored before the marker existed.
async fn without_marker(s: &mut Mem, t: NewTask) -> TaskId {
    let id = s.add_task(t).await.unwrap();
    if raw(s, id, ALLDAY).await.is_some() {
        set(s, id, &[(ALLDAY, None)]).await;
    }
    id
}

fn read(pairs: &[(&str, &str)], tz: Tz) -> Option<When> {
    let mut map: HashMap<String, String> =
        HashMap::from([("status".to_string(), "pending".to_string())]);
    map.extend(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    match parse_record(Uuid::nil(), &map, tz) {
        Record::Task(t) => t.when,
        other => panic!("expected a task, got {other:?}"),
    }
}

#[test]
fn the_marker_counts_only_while_it_equals_the_date() {
    let midnight = &secs(at(LA, 1, 5, 0));
    let other = &secs(at(LA, 1, 5, 7));
    // Equal: it has a time, everywhere.
    for tz in [LA, Berlin] {
        let marked = [("scheduled", midnight), (ALLDAY, midnight)];
        let marked = marked.map(|(k, v)| (k, v.as_str()));
        assert_eq!(read(&marked, tz), Some(nine(5)), "{tz}");
    }
    // Stale, as after a change in Taskwarrior: as without it.
    assert_eq!(
        read(&[("scheduled", midnight), (ALLDAY, other)], LA),
        Some(day(5))
    );
    assert_eq!(
        read(&[("scheduled", other), (ALLDAY, midnight)], LA),
        Some(When::At(at(LA, 1, 5, 7)))
    );
    // Without it.
    assert_eq!(read(&[("scheduled", midnight)], LA), Some(day(5)));
    assert_eq!(
        read(&[("scheduled", other)], LA),
        Some(When::At(at(LA, 1, 5, 7)))
    );
    // A day is all-day, everywhere.
    for tz in [LA, Berlin] {
        let all_day = [("scheduled", midnight.as_str()), (ALLDAY, "2027-01-05")];
        assert_eq!(read(&all_day, tz), Some(day(5)), "{tz}");
    }
    // Not a date, and no date.
    assert_eq!(read(&[("scheduled", "x"), (ALLDAY, "x")], LA), None);
    assert_eq!(read(&[(ALLDAY, midnight)], LA), None);
}

#[tokio::test]
async fn a_time_in_berlin_is_one_in_los_angeles() {
    let mut s = berlin().await;
    let id = s.add_task(new(nine(5), true)).await.unwrap();
    s.set_tz(LA).await.unwrap();
    assert_eq!(when(&s, id), Some(nine(5)));
    s.update_task(id, title("renamed")).await.unwrap();
    assert_eq!(when(&s, id), Some(nine(5)));
    let next = s.complete(id).await.unwrap().unwrap();
    assert_eq!(when(&s, next), Some(nine(6)));

    s.set_tz(Berlin).await.unwrap();
    assert_eq!(when(&s, id), Some(nine(5)));
    assert_eq!(when(&s, next), Some(nine(6)));
    let third = s.complete(next).await.unwrap().unwrap();
    s.set_tz(LA).await.unwrap();
    assert_eq!(when(&s, third), Some(nine(7)));
}

#[tokio::test]
async fn midnight_on_purpose_keeps_its_time() {
    let mut s = berlin().await;
    let midnight = When::At(at(Berlin, 1, 5, 0));
    let id = s.add_task(new(midnight.clone(), false)).await.unwrap();
    assert_eq!(when(&s, id), Some(midnight.clone()));
    // To all-day on the same day and back: `scheduled` stays the same.
    s.update_task(id, to(Some(day(5)))).await.unwrap();
    assert_eq!(when(&s, id), Some(day(5)));
    s.update_task(id, to(Some(midnight.clone()))).await.unwrap();
    assert_eq!(when(&s, id), Some(midnight));
    s.update_task(id, to(None)).await.unwrap();
    assert_eq!(when(&s, id), None);
    assert_eq!(raw(&mut s, id, ALLDAY).await, None);
}

#[tokio::test]
async fn undo_takes_the_marker_back_too() {
    let mut s = berlin().await;
    let id = s.add_task(new(nine(5), true)).await.unwrap();
    let marker = raw(&mut s, id, ALLDAY).await;
    assert!(marker.is_some());
    for change in [Some(day(5)), Some(nine(8)), None] {
        if change.is_none() {
            // A repeat keeps its date.
            let one_off = TaskPatch {
                repeat: Some(None),
                ..TaskPatch::default()
            };
            s.update_task(id, one_off).await.unwrap();
        }
        s.update_task(id, to(change)).await.unwrap();
        assert_ne!(raw(&mut s, id, ALLDAY).await, marker);
        assert!(s.undo().await.unwrap());
        assert_eq!(raw(&mut s, id, ALLDAY).await, marker);
        s.set_tz(LA).await.unwrap();
        assert_eq!(when(&s, id), Some(nine(5)));
        s.set_tz(Berlin).await.unwrap();
    }
}

#[tokio::test]
async fn only_a_change_of_the_date_marks_an_older_task() {
    let mut s = berlin().await;
    let id = without_marker(&mut s, new(nine(5), true)).await;
    // Read as all-day here, so nothing here may settle what it is.
    s.set_tz(LA).await.unwrap();
    assert_eq!(when(&s, id), Some(day(5)));
    s.update_task(id, title("renamed")).await.unwrap();
    let next = s.complete(id).await.unwrap().unwrap();
    for id in [id, next] {
        assert_eq!(raw(&mut s, id, ALLDAY).await, None);
    }
    s.set_tz(Berlin).await.unwrap();
    assert_eq!(when(&s, id), Some(nine(5)));
    assert_eq!(when(&s, next), Some(nine(6)));

    // Taskwarrior's all-day date from Los Angeles has a time in Berlin:
    // completing it there doesn't settle that either.
    let third = s.complete(next).await.unwrap().unwrap();
    assert_eq!(raw(&mut s, third, ALLDAY).await, None);
    s.update_task(third, to(Some(nine(9)))).await.unwrap();
    s.set_tz(LA).await.unwrap();
    assert_eq!(when(&s, third), Some(nine(9)));
}

#[tokio::test]
async fn a_date_from_taskwarrior_makes_the_marker_count_for_nothing() {
    let mut s = store_at(LA, at(LA, 1, 4, 12)).await;
    let id = s.add_task(new(nine(5), true)).await.unwrap();
    let midnight = |d| secs(at(LA, 1, d, 0));
    // `task modify scheduled:2027-01-04`: a date without a time.
    set(&mut s, id, &[("scheduled", Some(&midnight(4)))]).await;
    assert_eq!(when(&s, id), Some(day(4)));
    // The next one is on the day of the marker left behind.
    let next = s.complete(id).await.unwrap().unwrap();
    assert_eq!(when(&s, next), Some(day(5)));

    // It moved an all-day repeat and left the day key: a time set here counts.
    let id = s.add_task(new(day(5), false)).await.unwrap();
    let at_seven = secs(at(LA, 1, 6, 7));
    set(&mut s, id, &[("scheduled", Some(&at_seven))]).await;
    assert_eq!(raw(&mut s, id, ALLDAY).await.as_deref(), Some("2027-01-05"));
    s.update_task(id, to(Some(nine(5)))).await.unwrap();
    assert_eq!(when(&s, id), Some(nine(5)));
}

/// 0.14.0 takes the marker for no day, and leaves it when it changes the date
/// to another one with a time or to none.
#[tokio::test]
async fn an_older_velvet_can_change_the_date() {
    let mut s = store_at(LA, at(LA, 1, 4, 12)).await;
    let id = s.add_task(new(nine(5), false)).await.unwrap();
    let marker = raw(&mut s, id, ALLDAY).await;
    let midnight = |d| secs(at(LA, 1, d, 0));
    let seven = at(LA, 1, 6, 7);
    set(&mut s, id, &[("scheduled", Some(&secs(seven)))]).await;
    assert_eq!(when(&s, id), Some(When::At(seven)));
    set(&mut s, id, &[("scheduled", None)]).await;
    assert_eq!(when(&s, id), None);
    assert_eq!(raw(&mut s, id, ALLDAY).await, marker);
    // All-day on another day, then on the one it had a time on.
    for (d, name) in [(6, "2027-01-06"), (5, "2027-01-05")] {
        let all_day = [
            ("scheduled", Some(midnight(d))),
            (ALLDAY, Some(name.to_string())),
        ];
        set(
            &mut s,
            id,
            &all_day.each_ref().map(|(k, v)| (*k, v.as_deref())),
        )
        .await;
        for tz in [Berlin, LA] {
            s.set_tz(tz).await.unwrap();
            assert_eq!(when(&s, id), Some(day(d)), "{tz}");
        }
    }
}

#[tokio::test]
async fn a_new_rule_on_a_missed_repeat_moves_the_marker() {
    let every_other_day = || TaskPatch {
        repeat: new(day(5), true)
            .repeat
            .map(|r| Some(RepeatRule { interval: 2, ..r })),
        ..TaskPatch::default()
    };
    let mut s = store_at(LA, at(LA, 1, 8, 12)).await;
    let id = s.add_task(new(nine(5), true)).await.unwrap();
    s.update_task(id, every_other_day()).await.unwrap();
    assert_eq!(when(&s, id), Some(nine(8)));

    // A marker that didn't count is dropped, or it would on the new date.
    let id = s.add_task(new(nine(8), true)).await.unwrap();
    let five = secs(at(LA, 1, 5, 0));
    set(&mut s, id, &[("scheduled", Some(&five))]).await;
    s.update_task(id, every_other_day()).await.unwrap();
    assert_eq!(when(&s, id), Some(day(8)));
}

#[tokio::test]
async fn the_next_occurrence_after_the_clocks_change() {
    // Berlin goes to summer time on 28 March 2027, Los Angeles did on the 14th:
    // 09:00 in Berlin is 01:00 there on the 27th and 00:00 from the 28th.
    let mut s = store_at(Berlin, at(Berlin, 3, 27, 10)).await;
    let id = s
        .add_task(new(When::At(at(Berlin, 3, 27, 9)), true))
        .await
        .unwrap();
    let next = s.complete(id).await.unwrap().unwrap();
    s.set_tz(LA).await.unwrap();
    assert_eq!(when(&s, id), Some(When::At(at(Berlin, 3, 27, 9))));
    assert_eq!(when(&s, next), Some(When::At(at(Berlin, 3, 28, 9))));
}

async fn sync(s: &mut Mem, c: &Cloud) {
    s.syncs_with(Some(c.backup().account));
    s.sync_how(&mut c.server(), false, How::Own).await.unwrap();
}

/// What the two devices show, one in Berlin and one in Los Angeles, after one
/// changed the date `was` to `first` and then the other to `second`, neither
/// knowing of the other. The one that changed it first syncs last if `late`.
async fn both_change(
    was: When,
    first: Option<When>,
    second: Option<When>,
    late: bool,
) -> [Option<When>; 2] {
    let cloud = Cloud::new(false);
    let (mut a, mut b) = (mem_store(Berlin).await, mem_store(Berlin).await);
    // The later change is a second later, however fast this runs.
    let ahead = at(Berlin, 1, 4, 12) - Utc::now();
    a.set_clock_offset(ahead);
    b.set_clock_offset(ahead + chrono::Duration::seconds(1));
    let id = a.add_task(new(was, false)).await.unwrap();
    sync(&mut a, &cloud).await;
    sync(&mut b, &cloud).await;
    a.update_task(id, to(first)).await.unwrap();
    b.update_task(id, to(second)).await.unwrap();
    let order = if late { [1, 0, 1] } else { [0, 1, 0] };
    for device in order {
        sync([&mut a, &mut b][device], &cloud).await;
    }
    for key in ["scheduled", ALLDAY] {
        assert_eq!(
            raw(&mut a, id, key).await,
            raw(&mut b, id, key).await,
            "{key}"
        );
    }
    b.set_tz(LA).await.unwrap();
    [when(&a, id), when(&b, id)]
}

#[tokio::test]
async fn two_devices_change_the_date_at_once() {
    // The later change wins, whole.
    for late in [false, true] {
        for (first, second) in [
            (Some(nine(6)), Some(nine(7))),
            (Some(nine(7)), Some(day(6))),
            (Some(nine(7)), None),
            (None, Some(nine(7))),
            (Some(day(6)), Some(nine(7))),
            (Some(day(7)), Some(nine(7))),
        ] {
            let shown = both_change(nine(5), first.clone(), second.clone(), late).await;
            assert_eq!(shown, [second.clone(), second], "after {first:?}");
        }
        // But for all-day on a day at whose midnight it already was: that
        // writes no `scheduled`, so the earlier one stays. As without a marker.
        let midnight = When::At(at(Berlin, 1, 5, 0));
        assert_eq!(
            both_change(midnight, Some(nine(7)), Some(day(5)), late).await,
            [Some(nine(7)), Some(day(7))]
        );
    }
}
