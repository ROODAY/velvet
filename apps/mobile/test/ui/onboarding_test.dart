import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/device_io.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

FakeEngineApi _engine() {
  final mine = summary('My Tasks', open: 0);
  return FakeEngineApi()
    ..listsResult = [mine]
    ..views[mine.key] = view(mine);
}

void main() {
  testWidgets('welcome_three_choices', (tester) async {
    var left = 0;
    final app = await pumpVelvet(
      tester,
      _engine(),
      mode: DeviceMode.welcome,
      hooks: AppHooks(onLeftWelcome: () => left++),
    );
    expect(find.text('Create account'), findsOneWidget);
    expect(find.text('Sign in'), findsOneWidget);
    expect(find.text('Set up with a code'), findsOneWidget);
    expect(find.text('Use on this device only'), findsOneWidget);
    expect(left, 0);

    await tester.tap(find.text('Use on this device only'));
    await tester.pumpAndSettle();
    expect(app.settings.mode, DeviceMode.local);
    expect(find.text('Welcome to Velvet'), findsNothing);
    expect(find.text('My Tasks'), findsWidgets); // Home
    expect(left, 1);
    expect(app.engine.calls.where((c) => c.startsWith('sync')), isEmpty);
  });
}
