import '../rust/api/policy.dart' as core;
import '../rust/api/types.dart';

/// The core's reminder policy. The scheduler only moves data in and out; what
/// fires now, what waits, and what counts as shown is decided behind this.
abstract class ReminderPolicy {
  /// Drops shown keys whose fire time is long past.
  Map<String, int> pruneShown(Map<String, int> shown, int nowMs);

  /// What to show now and which timers to arm, skipping [shown] keys.
  ReminderPlanDto plan(
    List<ReminderDto> list,
    int nowMs,
    Map<String, int> shown,
  );

  /// The key identifying one showing of [r].
  String key(ReminderDto r);
}

/// The real policy, from the Rust core.
class CoreReminderPolicy implements ReminderPolicy {
  const CoreReminderPolicy();

  @override
  Map<String, int> pruneShown(Map<String, int> shown, int nowMs) =>
      core.pruneShown(shown: shown, nowMs: nowMs);

  @override
  ReminderPlanDto plan(
    List<ReminderDto> list,
    int nowMs,
    Map<String, int> shown,
  ) => core.planReminders(list: list, nowMs: nowMs, shown: shown);

  @override
  String key(ReminderDto r) => core.reminderKey(r: r);
}
