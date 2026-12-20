import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/views.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import '../support/fake_engine.dart';
import '../support/fakes.dart';

void main() {
  tzdata.initializeTimeZones();
  setUp(() => tz.setLocalLocation(tz.UTC));
  const ListKeyDto key = ListKeyDto.myTasks();
  const summary = ListSummaryDto(
    key: key,
    name: 'My Tasks',
    sort: SortModeDto.myOrder,
    openCount: 0,
  );
  const view = ListViewDto(list: summary, open: [], completed: []);

  test('refetches_on_change', () {
    fakeAsync((fa) {
      final engine = FakeEngineApi()..views[key] = view;
      final c = ViewsController(
        engine,
        FakeClock(DateTime.utc(2026, 12, 3, 12)),
      );
      expect(c.today, '2026-12-03');
      expect(engine.calls, contains('lists:2026-12-03'));
      expect(engine.calls, contains('starred:2026-12-03'));
      var notified = 0;
      c.addListener(() => notified++);

      expect(c.viewOf(key), view);
      c.viewOf(key);
      expect(
        engine.calls.where((x) => x.startsWith('listView')).length,
        1,
        reason: 'cached per revision',
      );

      engine.listsResult = const [summary];
      engine.emitChange(2);
      fa.flushMicrotasks();
      expect(c.lists, const [summary]);
      expect(notified, 1);
      c.viewOf(key);
      expect(engine.calls.where((x) => x.startsWith('listView')).length, 2);
      c.dispose();
    });
  });

  test('midnight_rolls_today', () {
    fakeAsync((fa) {
      final clock = FakeClock(DateTime.utc(2026, 12, 3, 23, 59, 59));
      final engine = FakeEngineApi();
      final c = ViewsController(engine, clock);
      expect(c.today, '2026-12-03');
      clock.set(DateTime.utc(2026, 12, 4, 0, 0, 1));
      fa.elapse(const Duration(seconds: 2));
      expect(c.today, '2026-12-04');
      expect(engine.calls, contains('lists:2026-12-04'));
      // Re-armed for the next day.
      clock.set(DateTime.utc(2026, 12, 5, 0, 0, 1));
      fa.elapse(const Duration(days: 1));
      expect(c.today, '2026-12-05');
      c.dispose();
    });
  });

  test('redraws when the next task time passes', () {
    fakeAsync((fa) {
      final start = DateTime.utc(2026, 12, 3, 12);
      final clock = FakeClock(start);
      final engine = FakeEngineApi()
        ..nextChangeMs = start
            .add(const Duration(minutes: 5))
            .millisecondsSinceEpoch;
      final c = ViewsController(engine, clock);
      var redraws = 0;
      c.addListener(() => redraws++);
      fa.elapse(const Duration(minutes: 4, seconds: 59));
      expect(redraws, 0);
      clock.set(start.add(const Duration(minutes: 5, seconds: 1)));
      engine.nextChangeMs = null;
      fa.elapse(const Duration(seconds: 2));
      expect(redraws, 1);
      // Nothing left today: the next one is midnight's.
      fa.elapse(const Duration(hours: 11));
      expect(redraws, 1);
      c.dispose();
    });
  });

  test('refresh on resume picks up a new day', () {
    fakeAsync((fa) {
      final clock = FakeClock(DateTime.utc(2026, 12, 3, 12));
      final c = ViewsController(FakeEngineApi(), clock);
      clock.set(DateTime.utc(2026, 12, 4, 8));
      c.refresh();
      expect(c.today, '2026-12-04');
      c.dispose();
    });
  });

  test('today_follows_engine_zone', () {
    fakeAsync((fa) {
      // 2026-12-04 03:00Z is still Dec 3 in Los Angeles.
      final clock = FakeClock(DateTime.utc(2026, 12, 4, 3));
      final engine = FakeEngineApi();
      tz.setLocalLocation(tz.getLocation('America/Los_Angeles'));
      final c = ViewsController(engine, clock);
      expect(c.today, '2026-12-03');
      expect(engine.calls, contains('lists:2026-12-03'));
      // Midnight in LA is 08:00Z; the timer waits 5 h, not 21 h.
      clock.set(DateTime.utc(2026, 12, 4, 8, 0, 1));
      fa.elapse(const Duration(hours: 5, seconds: 1));
      expect(c.today, '2026-12-04');
      c.dispose();
    });
  });
}
