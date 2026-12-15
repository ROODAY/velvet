import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/ui/task/date_time_picker.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

const _daily = RepeatRuleDto(
  freq: FreqDto.daily,
  interval: 1,
  weekdays: [],
  end: RepeatEndDto.never(),
);

void main() {
  for (final scale in [1.0, 2.0]) {
    testWidgets('date_dialog_fits_at_text_scale_$scale', (tester) async {
      tester.view.physicalSize = const Size(1080, 2400);
      tester.view.devicePixelRatio = 2.75;
      // The OS font-size setting, which the app's MediaQuery reports.
      tester.platformDispatcher.textScaleFactorTestValue = scale;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      final key = GlobalKey<NavigatorState>();
      await pumpVelvet(tester, FakeEngineApi(), navigatorKey: key);

      final at = DateTime.utc(2026, 12, 4, 11).millisecondsSinceEpoch;
      showDateTimePicker(
        key.currentContext!,
        when: WhenDto.at(at),
        repeat: _daily,
      );
      await tester.pumpAndSettle();

      expect(find.text('Cancel'), findsOneWidget);
      final scaler = MediaQuery.of(
        tester.element(find.text('Cancel')),
      ).textScaler;
      expect(scaler.scale(10), 10 * scale);
      final e = tester.takeException();
      if (e is FlutterError) debugPrint(e.toStringDeep());
      expect(e, isNull);
      // A day cell is 40 dp at normal text and grows with it.
      final cell = tester.getSize(
        find.ancestor(of: find.text('15'), matching: find.byType(InkResponse)),
      );
      expect(cell.height, scale == 1.0 ? 40 : greaterThan(40));
    });
  }
}
