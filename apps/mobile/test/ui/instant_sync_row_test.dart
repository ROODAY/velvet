import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/push/push_service.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fake_io.dart';
import '../support/fake_push.dart';
import '../support/pump_app.dart';

const _account = AccountRecord(
  email: 'me@example.com',
  clientId: 'fake-client',
  keyFormat: 2,
);

Future<FakePushService> _service(InstantSyncState s, {String? label}) async {
  SharedPreferences.setMockInitialValues({});
  return FakePushService(await AppSettings.load(), fakeState: s, label: label);
}

Future<void> _open(
  WidgetTester tester,
  FakePushService push, {
  FakeDeviceIo? io,
}) async {
  await pumpVelvet(
    tester,
    FakeEngineApi(),
    account: _account,
    push: push,
    io: io ?? FakeDeviceIo(),
  );
  await tester.tap(find.byIcon(Icons.settings_outlined));
  await tester.pumpAndSettle();
}

void main() {
  const copy = {
    InstantSyncState.off: 'Off',
    InstantSyncState.noDistributor:
        'Install a push app such as ntfy for instant sync',
    InstantSyncState.choose: 'Choose a push app',
    InstantSyncState.unavailable:
        "Instant sync isn't available right now. Velvet still syncs about "
        'every 15 minutes.',
  };
  for (final e in copy.entries) {
    testWidgets('subtitle_for_${e.key.name}', (tester) async {
      await _open(tester, await _service(e.key));
      expect(find.text('Instant sync'), findsOneWidget);
      expect(find.text(e.value), findsOneWidget);
    });
  }

  testWidgets('subtitle_for_on_names_the_push_app', (tester) async {
    await _open(tester, await _service(InstantSyncState.on, label: 'ntfy'));
    expect(find.text('On, through ntfy'), findsOneWidget);
    expect(tester.widget<Switch>(find.byType(Switch)).value, isTrue);
  });

  testWidgets('hidden_shows_no_row', (tester) async {
    await _open(tester, await _service(InstantSyncState.hidden));
    expect(find.text('Instant sync'), findsNothing);
  });

  testWidgets('switch_calls_setEnabled', (tester) async {
    final push = await _service(InstantSyncState.on, label: 'ntfy');
    await _open(tester, push);
    await tester.tap(find.byType(Switch));
    await tester.pumpAndSettle();
    expect(push.wanted, isFalse);
    expect(find.text('Off'), findsOneWidget);
  });

  testWidgets('install_line_opens_the_ntfy_page', (tester) async {
    final io = FakeDeviceIo();
    final push = await _service(InstantSyncState.noDistributor);
    await _open(tester, push, io: io);
    await tester.tap(
      find.text('Install a push app such as ntfy for instant sync'),
    );
    await tester.pumpAndSettle();
    expect(io.opened, [Uri.parse('https://docs.ntfy.sh/subscribe/phone/')]);
  });

  testWidgets('picker_lists_labels_and_chooses', (tester) async {
    final push = await _service(InstantSyncState.choose)
      ..apps = [
        (package: 'io.ntfy', label: 'ntfy'),
        (package: 'org.other', label: 'Other push'),
      ];
    await _open(tester, push);
    await tester.tap(find.text('Choose a push app').last);
    await tester.pumpAndSettle();
    expect(find.text('ntfy'), findsOneWidget);
    expect(find.text('Other push'), findsOneWidget);
    await tester.tap(find.text('Other push'));
    await tester.pumpAndSettle();
    expect(push.chosen, ['org.other']);
  });
}
