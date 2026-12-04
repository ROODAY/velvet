import 'package:flutter_test/flutter_test.dart';
import 'package:prio/main.dart';

import 'support/fake_engine.dart';

void main() {
  testWidgets('placeholder home shows the app name', (tester) async {
    await tester.pumpWidget(PrioApp(engine: FakeEngineApi()));
    expect(find.text('Prio'), findsOneWidget);
  });
}
