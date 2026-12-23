//! Pure policy functions: repeat validation and the reminder plan.

use super::types::*;
use std::collections::HashMap;
use velvet_core::reminders;

/// Checks a repeat the way saving the task would, without saving anything.
#[flutter_rust_bridge::frb(sync)]
pub fn check_repeat(
    rule: RepeatRuleDto,
    when: Option<WhenDto>,
    deadline: Option<String>,
) -> BridgeResult<()> {
    let rule = velvet_core::RepeatRule::try_from(rule)?;
    let when = when.map(velvet_core::When::try_from).transpose()?;
    let deadline = deadline.as_deref().map(parse_date).transpose()?;
    Ok(velvet_core::repeat::check_schedule(
        &rule,
        when.as_ref(),
        deadline,
    )?)
}

/// Checks the name of a new tag, and returns the name to store: without the
/// spaces around it and a `#` in front. Fails with the reason.
#[flutter_rust_bridge::frb(sync)]
pub fn check_tag(name: String) -> BridgeResult<String> {
    Ok(velvet_core::tags::check_tag(&name)?)
}

/// The reminders to show now and to arm timers for, skipping `shown` keys.
#[flutter_rust_bridge::frb(sync)]
pub fn plan_reminders(
    list: Vec<ReminderDto>,
    now_ms: i64,
    shown: HashMap<String, i64>,
) -> BridgeResult<ReminderPlanDto> {
    let list = convert_reminders(list)?;
    Ok(reminders::plan(&list, instant(now_ms)?, &shown).into())
}

/// Drops shown keys whose fire time is more than 48 hours old.
#[flutter_rust_bridge::frb(sync)]
pub fn prune_shown(shown: HashMap<String, i64>, now_ms: i64) -> BridgeResult<HashMap<String, i64>> {
    Ok(reminders::prune_shown(shown, instant(now_ms)?))
}

/// The key identifying one showing of a reminder.
#[flutter_rust_bridge::frb(sync)]
pub fn reminder_key(r: ReminderDto) -> BridgeResult<String> {
    Ok(reminders::reminder_key(&r.try_into()?))
}

fn convert_reminders(list: Vec<ReminderDto>) -> BridgeResult<Vec<velvet_core::Reminder>> {
    list.into_iter().map(TryInto::try_into).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rem(ms: i64, title: &str) -> ReminderDto {
        ReminderDto {
            task: uuid::Uuid::new_v4().to_string(),
            title: title.into(),
            fire_at: ms,
            all_day: false,
            nag: None,
        }
    }

    #[test]
    fn plan_reminders_matches_core() {
        let now = 1_800_000_000_000_i64;
        let min = 60_000;
        let list = vec![
            rem(now - 2 * min, "just due"),
            rem(now - 30 * min, "late"),
            rem(now + 10 * min, "soon"),
            rem(now - 3 * 3_600_000, "too old"),
            rem(now + 3_600_000, "shown already"),
        ];
        let shown_key = reminder_key(list[4].clone()).unwrap();
        let shown: HashMap<String, i64> = [(shown_key, list[4].fire_at)].into();

        let via_dto = plan_reminders(list.clone(), now, shown.clone()).unwrap();
        let core_list: Vec<velvet_core::Reminder> =
            list.into_iter().map(|r| r.try_into().unwrap()).collect();
        let via_core: ReminderPlanDto = reminders::plan(
            &core_list,
            chrono::DateTime::from_timestamp_millis(now).unwrap(),
            &shown,
        )
        .into();
        assert_eq!(via_dto, via_core);
        assert!(!via_dto.fire_now.is_empty() && !via_dto.timers.is_empty());

        let pruned = prune_shown(
            [
                ("old".to_string(), now - 49 * 3_600_000),
                ("new".to_string(), now),
            ]
            .into(),
            now,
        )
        .unwrap();
        assert_eq!(pruned.keys().collect::<Vec<_>>(), vec!["new"]);
    }

    #[test]
    fn check_repeat_delegates_to_core() {
        let rule = RepeatRuleDto {
            freq: FreqDto::Daily,
            interval: 1,
            weekdays: vec![],
            monthly: None,
            end: RepeatEndDto::Never,
        };
        let when = Some(WhenDto::AllDay("2026-12-04".into()));
        assert!(check_repeat(rule.clone(), when.clone(), None).is_ok());
        assert_eq!(
            check_repeat(rule.clone(), None, None).unwrap_err().kind,
            "invalid_input"
        );
        assert_eq!(
            check_repeat(rule, when, Some("2026-13-01".into()))
                .unwrap_err()
                .kind,
            "invalid_input"
        );
    }
}
