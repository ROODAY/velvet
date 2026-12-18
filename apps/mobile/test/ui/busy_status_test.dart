import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/ui/account/sign_in_flow.dart';

void main() {
  testWidgets('a long step says that it is still at work', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(home: Scaffold(body: BusyStatus('Signing in…'))),
    );
    await tester.pump(const Duration(seconds: 3));
    expect(find.text('Signing in…'), findsOneWidget);
    expect(find.textContaining('Still working'), findsNothing);
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Signing in…'), findsOneWidget);
    expect(find.textContaining('Still working'), findsOneWidget);
  });
}
