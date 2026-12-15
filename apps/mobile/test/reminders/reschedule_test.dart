import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/reminders/reschedule.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

void main() {
  setUpAll(tzdata.initializeTimeZones);

  final utc = tz.UTC;
  // 2026-12-04 10:00 UTC.
  final morning = testNow;
  final evening = DateTime.utc(2026, 12, 4, 17, 30);

  WhenDto at(int y, int m, int d, int h, int min) =>
      WhenDto.at(DateTime.utc(y, m, d, h, min).millisecondsSinceEpoch);

  group('rescheduledWhen', () {
    test('later_today_is_5pm_today', () {
      expect(
        rescheduledWhen(RescheduleChoice.laterToday, null, morning, utc),
        at(2026, 12, 4, 17, 0),
      );
      // Even for a timed task: it moves to 17:00.
      expect(
        rescheduledWhen(
          RescheduleChoice.laterToday,
          at(2026, 12, 4, 9, 15),
          morning,
          utc,
        ),
        at(2026, 12, 4, 17, 0),
      );
    });

    test('later_today_is_offered_until_5pm', () {
      expect(laterTodayOffered(morning, utc), isTrue);
      expect(laterTodayOffered(DateTime.utc(2026, 12, 4, 16, 59), utc), isTrue);
      expect(laterTodayOffered(evening, utc), isFalse);
    });

    test('tomorrow_and_next_week_keep_the_time_of_day', () {
      final timed = at(2026, 12, 2, 8, 45);
      expect(
        rescheduledWhen(RescheduleChoice.tomorrow, timed, morning, utc),
        at(2026, 12, 5, 8, 45),
      );
      expect(
        rescheduledWhen(RescheduleChoice.nextWeek, timed, morning, utc),
        at(2026, 12, 11, 8, 45),
      );
    });

    test('date_only_stays_date_only', () {
      const day = WhenDto.allDay('2026-12-01');
      expect(
        rescheduledWhen(RescheduleChoice.tomorrow, day, morning, utc),
        const WhenDto.allDay('2026-12-05'),
      );
      expect(
        rescheduledWhen(RescheduleChoice.nextWeek, day, morning, utc),
        const WhenDto.allDay('2026-12-11'),
      );
      expect(
        rescheduledWhen(RescheduleChoice.tomorrow, null, morning, utc),
        const WhenDto.allDay('2026-12-05'),
      );
    });

    test('month_end_rolls_over', () {
      final dec30 = DateTime.utc(2026, 12, 30, 10);
      expect(
        rescheduledWhen(RescheduleChoice.nextWeek, null, dec30, utc),
        const WhenDto.allDay('2027-01-06'),
      );
    });
  });

  group('sheet', () {
    Future<(FakeEngineApi, GlobalKey<NavigatorState>)> open(
      WidgetTester tester, {
      TaskItemDto? task,
    }) async {
      final engine = FakeEngineApi()
        ..listsResult = [summary('My Tasks')]
        ..views[const ListKeyDto.myTasks()] = view(summary('My Tasks'));
      if (task != null) engine.tasks[task.id] = task;
      final key = GlobalKey<NavigatorState>();
      await pumpVelvet(tester, engine, navigatorKey: key);
      showRescheduleSheet(key.currentContext!, 'x');
      await tester.pumpAndSettle();
      return (engine, key);
    }

    testWidgets('offers_the_four_choices', (tester) async {
      await open(tester);
      expect(find.text('Later today (5 PM)'), findsOneWidget);
      expect(find.text('Tomorrow'), findsOneWidget);
      expect(find.text('Next week'), findsOneWidget);
      expect(find.text('Custom'), findsOneWidget);
    });

    testWidgets('tomorrow_sends_update_task_with_the_new_when', (tester) async {
      final (engine, _) = await open(
        tester,
        task: item('x', id: 'x', when: at(2026, 12, 3, 8, 30)),
      );
      await tester.tap(find.text('Tomorrow'));
      await tester.pumpAndSettle();
      final cmd = engine.commands.single as CommandDto_UpdateTask;
      expect(cmd.id, 'x');
      expect(cmd.patch.when, PatchWhen.set_(at(2026, 12, 5, 8, 30)));
      expect(cmd.patch.repeat, isA<PatchRepeat_Keep>());
    });

    testWidgets('later_today_sends_5pm', (tester) async {
      final (engine, _) = await open(tester);
      await tester.tap(find.text('Later today (5 PM)'));
      await tester.pumpAndSettle();
      final cmd = engine.commands.single as CommandDto_UpdateTask;
      expect(cmd.patch.when, PatchWhen.set_(at(2026, 12, 4, 17, 0)));
    });

    testWidgets('custom_opens_the_date_time_picker', (tester) async {
      await open(tester);
      await tester.tap(find.text('Custom'));
      await tester.pumpAndSettle();
      expect(find.text('Set time'), findsOneWidget);
    });

    testWidgets('custom_picker_says_why_repeat_is_blocked', (tester) async {
      await open(
        tester,
        task: item('Pay rent', id: 'x', deadline: '2026-12-20'),
      );
      await tester.tap(find.text('Custom'));
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<ListTile>(find.widgetWithText(ListTile, 'Repeat'))
            .enabled,
        isFalse,
      );
      expect(
        find.text('Remove the deadline to repeat this task.'),
        findsOneWidget,
      );
    });

    testWidgets('custom_picker_blocks_repeat_for_a_taskwarrior_repeat', (
      tester,
    ) async {
      await open(
        tester,
        task: item('Water', id: 'x', repeatText: 'every monday'),
      );
      await tester.tap(find.text('Custom'));
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<ListTile>(find.widgetWithText(ListTile, 'Repeat'))
            .enabled,
        isFalse,
      );
      expect(find.text('Repeats: every monday'), findsOneWidget);
    });
  });
}
