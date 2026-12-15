import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/state/device_tz.dart';
import 'package:velvet/src/state/views.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import '../support/fake_engine.dart';
import '../support/fakes.dart';

void main() {
  test('a_zone_change_refreshes_views_and_rearms_midnight', () {
    tzdata.initializeTimeZones();
    tz.setLocalLocation(tz.UTC);
    fakeAsync((fa) {
      // 2026-12-04 20:00 UTC; Tokyo (+9) is already 05:00 on the 5th.
      final clock = FakeClock(DateTime.utc(2026, 12, 4, 20));
      final engine = FakeEngineApi();
      final views = ViewsController(engine, clock);
      var zone = 'UTC';
      final deviceTz = DeviceTz(
        engine,
        initial: 'UTC',
        readZone: () async => zone,
      );
      views.followZone(deviceTz.changed);
      var notified = 0;
      views.addListener(() => notified++);
      expect(views.today, '2026-12-04');

      zone = 'Asia/Tokyo';
      deviceTz.apply();
      fa.flushMicrotasks();
      expect(notified, 1);
      expect(views.today, '2026-12-05');

      // Midnight now means Tokyo's: 19 hours on, not 4.
      final refreshes = engine.calls
          .where((c) => c.startsWith('lists:'))
          .length;
      fa.elapse(const Duration(hours: 5));
      expect(
        engine.calls.where((c) => c.startsWith('lists:')).length,
        refreshes,
        reason: 'the UTC midnight timer must be gone',
      );
      fa.elapse(const Duration(hours: 15));
      expect(
        engine.calls.where((c) => c.startsWith('lists:')).length,
        greaterThan(refreshes),
      );
      views.dispose();
    });
  });
}
