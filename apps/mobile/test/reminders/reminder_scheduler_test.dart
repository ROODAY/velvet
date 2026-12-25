import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/reminders/notifier.dart';
import 'package:velvet/src/reminders/reminder_scheduler.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import '../support/fake_engine.dart';
import '../support/fake_reminders.dart';
import '../support/fakes.dart';
import '../support/pump_app.dart' show testNow;

final nowMs = testNow.millisecondsSinceEpoch;

ReminderDto reminder(String task, int fireAt, {bool allDay = false}) =>
    ReminderDto(task: task, title: 'T $task', fireAt: fireAt, allDay: allDay);

void main() {
  late FakeEngineApi engine;
  late FakeNotifier notifier;
  late FakeClock clock;
  late AppSettings settings;
  late FakePolicy policy;

  setUp(() async {
    tzdata.initializeTimeZones();
    tz.setLocalLocation(tz.UTC);
    SharedPreferences.setMockInitialValues({});
    settings = await AppSettings.load();
    engine = FakeEngineApi();
    notifier = FakeNotifier();
    clock = FakeClock(testNow);
    policy = FakePolicy.byTime();
  });

  ReminderScheduler make() =>
      ReminderScheduler(engine, settings, notifier, clock, policy: policy);

  test('schedules_timers_and_fires_due_now', () async {
    engine.remindersResult = [
      reminder('due', nowMs - 1000),
      reminder('later', nowMs + 60000),
    ];
    await make().replan();

    expect(notifier.shown.map((n) => n.title), ['T due']);
    expect(notifier.shown.single.payload, 'due|${nowMs - 1000}');
    expect(notifier.shown.single.body, isNull);
    expect(notifier.pending, hasLength(1));
    final s = notifier.pending.single;
    expect(s.payload, 'later|${nowMs + 60000}');
    expect(s.title, 'T later');
    expect(s.body, isNull);
    expect(
      s.at,
      DateTime.fromMillisecondsSinceEpoch(nowMs + 60000, isUtc: true),
    );
    expect(s.id, notificationId('later@${nowMs + 60000}'));
    expect(settings.shownReminders, {'due@${nowMs - 1000}': nowMs - 1000});
  });

  test('asks_for_two_days_back_and_a_week_ahead', () async {
    await make().replan();
    final a = engine.reminderArgs.single;
    expect(a.from, nowMs - 48 * 3600000);
    expect(a.to, nowMs + 7 * 86400000);
    expect(a.allDayMinutes, defaultReminderMinutes);
  });

  test('late_one_is_marked_late', () async {
    engine.remindersResult = [
      reminder('late', nowMs - 600000),
      reminder('fresh', nowMs - 1000),
    ];
    await make().replan();
    expect(notifier.shown.map((n) => n.title), ['Late: T late', 'T fresh']);
  });

  test('replan_after_restart_does_not_refire_shown', () async {
    engine.remindersResult = [reminder('due', nowMs - 1000)];
    await make().replan();
    expect(notifier.shown, hasLength(1));

    // A new process: same stored settings, fresh scheduler and notifier.
    final again = FakeNotifier();
    await ReminderScheduler(
      engine,
      settings,
      again,
      clock,
      policy: policy,
    ).replan();
    expect(again.shown, isEmpty);
    expect(settings.shownReminders, hasLength(1));
  });

  test('reminder_time_off_drops_date_only_not_timed', () async {
    // The core owns the rule (see the host test); the scheduler's part is to
    // pass the setting on, so the core can drop date-only reminders only.
    settings.reminderMinutes = null;
    await make().replan();
    expect(engine.reminderArgs.single.allDayMinutes, isNull);

    settings.reminderMinutes = 480;
    await make().replan();
    expect(engine.reminderArgs.last.allDayMinutes, 480);
  });

  test('date_only_uses_the_due_channel', () async {
    engine.remindersResult = [
      reminder('day', nowMs - 1000, allDay: true),
      reminder('timed', nowMs - 1000),
      reminder('day2', nowMs + 5000, allDay: true),
    ];
    await make().replan();
    expect(notifier.shown.map((n) => n.allDay), [true, false]);
    expect(notifier.pending.single.allDay, isTrue);
  });

  test('inexact_when_no_exact_permission', () async {
    engine.remindersResult = [reminder('later', nowMs + 60000)];
    notifier.exact = false;
    await make().replan();
    expect(notifier.pending.single.exact, isFalse);

    notifier.exact = true;
    await make().replan();
    expect(notifier.pending.single.exact, isTrue);
  });

  test('completed_task_cancelled_on_replan', () async {
    engine.remindersResult = [reminder('later', nowMs + 60000)];
    final s = make();
    await s.replan();
    expect(notifier.pending, hasLength(1));

    // Completed elsewhere and synced: the engine no longer returns it.
    engine.remindersResult = [];
    await s.replan();
    expect(notifier.pending, isEmpty);
    expect(notifier.cancelAllCalls, 2);
  });

  test('posted_notifications_older_than_the_look_back_are_cancelled', () async {
    final old = nowMs - 49 * 3600000;
    final recent = nowMs - 47 * 3600000;
    await settings.saveShown({'old@$old': old, 'recent@$recent': recent});
    final oldId = notificationId('old@$old');
    final recentId = notificationId('recent@$recent');
    const foreign = 12345; // not a reminder this app posted
    // Like the core, forget shown keys past the look-back.
    policy = _PruningPolicy();
    notifier.posted.addAll([oldId, recentId, foreign]);
    // The recent one is still in the plan; the old one has left the window.
    engine.remindersResult = [reminder('recent', recent)];

    await make().replan();

    expect(notifier.posted, {recentId, foreign});
  });

  test('native_fire_not_reshown', () async {
    final at = nowMs + 60000;
    engine.remindersResult = [reminder('soon', at)];
    final s = make();
    await s.replan();
    expect(notifier.pending, hasLength(1));
    expect(settings.armedReminders, {'soon@$at': at});

    // The OS fires the timer without Dart; a replan inside the late window
    // must not post it again.
    notifier.fire(notifier.pending.single.id);
    clock.set(testNow.add(const Duration(minutes: 2)));
    await s.replan();
    expect(notifier.shown, isEmpty);
    expect(settings.shownReminders, {'soon@$at': at});

    // And not after a restart either, nor once the 5 minute "late" mark passes.
    clock.set(testNow.add(const Duration(minutes: 10)));
    final again = FakeNotifier();
    await ReminderScheduler(
      engine,
      settings,
      again,
      clock,
      policy: policy,
    ).replan();
    expect(again.shown, isEmpty);
  });

  test('armed_past_due_that_never_fired_posts_late_once', () async {
    final at = nowMs + 60000;
    engine.remindersResult = [reminder('off', at)];
    final s = make();
    await s.replan();
    expect(notifier.pending, hasLength(1));

    // The phone was off (or force-stopped): the timer never fired, so it is
    // still pending in the OS list when the app next replans.
    clock.set(testNow.add(const Duration(minutes: 20)));
    await s.replan();
    expect(notifier.shown.map((n) => n.title), ['Late: T off']);
    expect(settings.shownReminders, {'off@$at': at});

    // A second replan does not post it again.
    await s.replan();
    expect(notifier.shown, hasLength(1));
    expect(notifier.pending, isEmpty);
  });

  test('native_fire_survives_new_scheduler_before_any_replan', () async {
    final at = nowMs + 60000;
    engine.remindersResult = [reminder('soon', at)];
    await make().replan();
    clock.set(testNow.add(const Duration(minutes: 2)));
    final again = FakeNotifier();
    await ReminderScheduler(
      engine,
      settings,
      again,
      clock,
      policy: policy,
    ).replan();
    expect(again.shown, isEmpty);
  });

  test('completed_task_removes_posted_notification', () async {
    engine.remindersResult = [reminder('due', nowMs - 1000)];
    final s = make();
    await s.replan();
    expect(notifier.posted, {notificationId('due@${nowMs - 1000}')});

    engine.remindersResult = [];
    await s.replan();
    expect(notifier.posted, isEmpty);
  });

  test('still_current_posted_notification_is_kept', () async {
    engine.remindersResult = [reminder('due', nowMs - 1000)];
    final s = make();
    await s.replan();
    await s.replan();
    expect(notifier.posted, hasLength(1));
    expect(notifier.shown, hasLength(1));
  });

  test('one_failing_show_does_not_stop_the_replan', () async {
    engine.remindersResult = [
      reminder('bad', nowMs - 1000),
      reminder('good', nowMs - 500),
      reminder('later', nowMs + 60000),
    ];
    notifier.failShowFor = 'T bad';
    await make().replan();
    expect(notifier.shown.map((n) => n.title), ['T good']);
    expect(settings.shownReminders.keys, ['good@${nowMs - 500}']);
    expect(notifier.pending, hasLength(1));
  });

  test('cap_400', () async {
    engine.remindersResult = [
      for (var i = 0; i < 450; i++) reminder('t$i', nowMs + 1000 + i),
    ];
    await make().replan();
    expect(notifier.pending, hasLength(400));
    expect(notifier.pending.first.payload, 't0|${nowMs + 1000}');
    expect(notifier.pending.last.payload, 't399|${nowMs + 1399}');
  });

  test('notification_ids_are_stable_and_positive', () {
    expect(notificationId('a@1'), notificationId('a@1'));
    expect(notificationId('a@1'), isNot(notificationId('a@2')));
    for (final k in ['a', 'task@1700000000000', 'zzzzzzzzzzzzzzzz']) {
      expect(notificationId(k), inInclusiveRange(0, 0x7fffffff));
    }
  });

  test('replans_run_one_at_a_time_in_order', () async {
    engine.remindersResult = [reminder('later', nowMs + 60000)];
    final s = make();
    await Future.wait([s.replan(), s.replan(), s.replan()]);
    expect(notifier.pending, hasLength(1));
    expect(notifier.cancelAllCalls, 3);
  });

  test('engine_changes_replan_once_after_500ms', () {
    fakeAsync((async) {
      final s = make()..start();
      engine.emitChange(1);
      async.elapse(const Duration(milliseconds: 300));
      engine.emitChange(2);
      async.elapse(const Duration(milliseconds: 400));
      async.flushMicrotasks();
      expect(engine.reminderArgs, isEmpty);
      async.elapse(const Duration(milliseconds: 150));
      async.flushMicrotasks();
      expect(engine.reminderArgs, hasLength(1));
      s.dispose();
    });
  });

  test('reminder_time_change_replans', () {
    fakeAsync((async) {
      final s = make()..start();
      settings.theme = ThemeChoice.dark;
      async.elapse(const Duration(seconds: 1));
      expect(engine.reminderArgs, isEmpty);
      settings.reminderMinutes = 600;
      async.elapse(const Duration(milliseconds: 600));
      async.flushMicrotasks();
      expect(engine.reminderArgs, hasLength(1));
      expect(engine.reminderArgs.single.allDayMinutes, 600);
      s.dispose();
    });
  });

  test('sync_and_zone_change_replan', () {
    fakeAsync((async) {
      final synced = Stream<void>.value(null).asBroadcastStream();
      final s = make()..start(synced: synced);
      async.elapse(const Duration(seconds: 1));
      async.flushMicrotasks();
      expect(engine.reminderArgs, hasLength(1));
      s.dispose();
    });
  });

  test('replan_does_not_retrigger_itself', () {
    fakeAsync((async) {
      engine.remindersResult = [
        reminder('due', nowMs - 1000),
        reminder('later', nowMs + 60000),
      ];
      final s = make()..start();
      engine.emitChange(1);
      // A replan saves the shown map (a settings notification) and arms
      // timers; neither may start another replan.
      async.elapse(const Duration(minutes: 10));
      async.flushMicrotasks();
      expect(engine.reminderArgs, hasLength(1));
      expect(notifier.cancelAllCalls, 1);
      s.dispose();
    });
  });

  // The foreground app and a background isolate each hold their own
  // SharedPreferences cache over the one persisted store. `resetStatic` makes
  // a second cache over the same mock store.
  test('concurrent_schedulers_do_not_refire', () async {
    final a = settings;
    SharedPreferences.resetStatic();
    final b = await AppSettings.load();
    expect(identical(a, b), isFalse);
    final x = reminder('x', nowMs - 1000);
    engine.remindersResult = [x];

    // A fires X.
    await ReminderScheduler(
      engine,
      a,
      notifier,
      clock,
      policy: policy,
    ).replan();
    expect(notifier.shown.map((n) => payloadTask(n.payload)), ['x']);
    // B loaded before that: its cache has no shown entry. It must not fire X.
    expect(b.shownReminders, isEmpty);
    await ReminderScheduler(
      engine,
      b,
      notifier,
      clock,
      policy: policy,
    ).replan();
    expect(notifier.shown.map((n) => payloadTask(n.payload)), ['x']);
    // And what B saved still holds X.
    SharedPreferences.resetStatic();
    final fresh = await AppSettings.load();
    expect(fresh.shownReminders, {'x@${nowMs - 1000}': nowMs - 1000});
  });

  test('save_shown_keeps_the_later_time_and_prunes', () async {
    final a = settings;
    SharedPreferences.resetStatic();
    final b = await AppSettings.load();
    await a.saveShown({'k': 100, 'old': 1});
    await b.saveShown(
      {'k': 50, 'j': 7},
      prune: (m) => {
        for (final e in m.entries)
          if (e.key != 'old') e.key: e.value,
      },
    );
    expect(b.shownReminders, {'k': 100, 'j': 7});
  });

  test('a_run_stopped_after_cancelling_posts_them_late', () async {
    final at = nowMs + 10 * 60000;
    engine.remindersResult = [reminder('a', at), reminder('b', at + 1000)];
    await make().replan();
    expect(notifier.pending, hasLength(2));

    notifier.stopArming = true;
    await expectLater(make().replan(), throwsStateError);
    expect(notifier.pending, isEmpty);
    notifier.stopArming = false;

    clock.set(testNow.add(const Duration(minutes: 12)));
    await make().replan();
    expect(notifier.shown.map((s) => s.title), ['Late: T a', 'Late: T b']);
    expect(settings.shownReminders.keys, ['a@$at', 'b@${at + 1000}']);
  });

  test('reload_notifies_only_when_a_value_changed', () async {
    var n = 0;
    settings.addListener(() => n++);
    await settings.reload();
    expect(n, 0);
    SharedPreferences.resetStatic();
    final other = await AppSettings.load();
    other.theme = ThemeChoice.dark;
    await Future<void>.delayed(Duration.zero);
    await settings.reload();
    expect(n, 1);
    expect(settings.theme, ThemeChoice.dark);
  });
}

/// [FakePolicy.byTime] that also drops shown keys older than 48 hours, as the
/// core's prune does.
class _PruningPolicy extends FakePolicy {
  _PruningPolicy() : super.byTime();

  @override
  Map<String, int> pruneShown(Map<String, int> shown, int nowMs) => {
    for (final e in shown.entries)
      if (e.value >= nowMs - 48 * 3600000) e.key: e.value,
  };
}
