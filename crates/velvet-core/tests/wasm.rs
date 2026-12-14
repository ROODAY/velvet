//! Browser (wasm32) checks of the repeat engine through the public API.
#![cfg(target_arch = "wasm32")]

use chrono::{NaiveDate, TimeZone, Utc, Weekday};
use velvet_core::{Freq, MonthlyBy, RepeatEnd, RepeatRule, When, next_when};
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const LA: chrono_tz::Tz = chrono_tz::America::Los_Angeles;

fn rule(freq: Freq) -> RepeatRule {
    RepeatRule {
        freq,
        interval: 1,
        weekdays: vec![],
        monthly: None,
        end: RepeatEnd::Never,
    }
}

#[wasm_bindgen_test]
fn weekly_two_days_across_dst() {
    let r = RepeatRule {
        interval: 2,
        weekdays: vec![Weekday::Mon, Weekday::Wed],
        ..rule(Freq::Weekly)
    };
    let cur = LA
        .with_ymd_and_hms(2026, 3, 4, 9, 0, 0)
        .unwrap()
        .with_timezone(&Utc);
    let want = LA
        .with_ymd_and_hms(2026, 3, 16, 9, 0, 0)
        .unwrap()
        .with_timezone(&Utc);
    assert_eq!(want.to_rfc3339(), "2026-03-16T16:00:00+00:00");
    assert_eq!(next_when(&r, &When::At(cur), 1, LA), Some(When::At(want)));
}

#[wasm_bindgen_test]
fn monthly_nth_weekday() {
    let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
    let r = RepeatRule {
        monthly: Some(MonthlyBy::NthWeekday {
            n: 2,
            weekday: Weekday::Tue,
        }),
        ..rule(Freq::Monthly)
    };
    assert_eq!(
        next_when(&r, &When::AllDay(d(2026, 1, 13)), 1, LA),
        Some(When::AllDay(d(2026, 2, 10)))
    );
}

#[wasm_bindgen_test]
fn encryption_keys_are_random_and_roundtrip() {
    use velvet_core::key::{EncryptionKey, KeyFormat, parse_key};
    let a = EncryptionKey::generate();
    let b = EncryptionKey::generate();
    assert_ne!(a, b);
    let secret = a.secret(KeyFormat::Raw);
    assert_eq!(secret.len(), 43);
    assert_eq!(secret, a.to_raw().into_bytes());
    assert_eq!(parse_key(&a.to_raw()).unwrap().key, a);
    assert_eq!(parse_key(&a.to_words()).unwrap().key, a);
}

mod engine {
    use super::*;
    use velvet_core::engine::{Command, CommandOutput, Engine, EngineConfig};
    use velvet_core::{ListKey, NewTask};

    fn cfg() -> EngineConfig {
        EngineConfig { tz: chrono_tz::UTC }
    }

    fn task(title: &str) -> NewTask {
        NewTask {
            list: ListKey::MyTasks,
            parent: None,
            title: title.into(),
            details: String::new(),
            when: None,
            deadline: None,
            starred: false,
            repeat: None,
        }
    }

    #[wasm_bindgen_test]
    async fn engine_in_memory_add_and_list() {
        let e = Engine::open_in_memory(cfg()).await.unwrap();
        let out = e.exec(Command::AddTask(task("one"))).await.unwrap();
        assert!(matches!(out, CommandOutput::Task(_)));
        assert_eq!(e.snapshot().tasks.len(), 1);
        assert_eq!(e.revision(), 1);
    }

    #[wasm_bindgen_test]
    async fn engine_indexeddb_persists() {
        let name = format!("velvet-test-{}", uuid::Uuid::new_v4());
        let e = Engine::open_indexeddb(&name, cfg()).await.unwrap();
        e.exec(Command::AddTask(task("kept"))).await.unwrap();
        drop(e);
        let e = Engine::open_indexeddb(&name, cfg()).await.unwrap();
        let snap = e.snapshot();
        assert_eq!(snap.tasks.len(), 1);
        assert_eq!(snap.tasks.values().next().unwrap().title, "kept");
    }
}
