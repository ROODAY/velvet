import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:prio/src/ui/device_io.dart';

import '../support/fake_engine.dart';
import '../support/fake_io.dart';
import '../support/pump_app.dart';

const _key = 'prio1:eyJ1IjoiaHR0cDovLzEyNy4wLjAuMTo4MDgwIn0';

FakeEngineApi _engine() {
  final mine = summary('My Tasks', open: 0);
  return FakeEngineApi()
    ..listsResult = [mine]
    ..views[mine.key] = view(mine)
    ..joinCheckResult = const JoinCheckDto(
      ask: false,
      sameAccount: false,
      remoteTasks: 0,
      localTasks: 0,
    );
}

const _ask = JoinCheckDto(
  ask: true,
  sameAccount: false,
  remoteTasks: 3,
  localTasks: 2,
);

PrioException _unreachable() =>
    const PrioException('sync_unreachable', 'sync server unreachable: nope');

/// The old Create / Join pages, which Welcome no longer links to (until
/// Task 10 removes them): opened by their routes.
const _oldPages = {
  'Create new key': '/pair/create',
  'Join with existing key': '/pair/join',
};

Future<void> _open(WidgetTester tester, String choice) async {
  final welcome = find.text('Welcome to Prio');
  final page = _oldPages[choice];
  if (page != null && welcome.evaluate().isNotEmpty) {
    unawaited(GoRouter.of(tester.element(welcome)).push(page));
  } else {
    await tester.tap(find.text(choice));
  }
  await tester.pumpAndSettle();
}

final _keyField = find.widgetWithText(TextField, 'Sync key');
final _serverField = find.byKey(const ValueKey('join-server-field'));

Future<void> _pasteAndContinue(WidgetTester tester, String text) async {
  await tester.enterText(_keyField, text);
  await tester.tap(find.text('Continue'));
  await tester.pumpAndSettle();
}

String _fieldText(WidgetTester tester, Finder f) =>
    tester.widget<TextField>(f).controller!.text;

/// Create new key: type the server, then Create key.
Future<void> _createKey(
  WidgetTester tester, [
  String server = 'https://tasks.example.com/sync',
]) async {
  await tester.enterText(find.byType(TextField), server);
  await tester.tap(find.text('Create key'));
  await tester.pumpAndSettle();
}

/// Welcome -> Join -> paste [_key] -> Join, up to the point checkJoin ran.
Future<void> _joinWith(WidgetTester tester) async {
  await _open(tester, 'Join with existing key');
  await _pasteAndContinue(tester, _key);
  await tester.tap(find.text('Join'));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('welcome_three_choices', (tester) async {
    var left = 0;
    final app = await pumpPrio(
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

    await _open(tester, 'Use on this device only');
    expect(app.settings.mode, DeviceMode.local);
    expect(find.text('Welcome to Prio'), findsNothing);
    expect(find.text('My Tasks'), findsWidgets); // Home
    expect(left, 1);
    expect(app.engine.calls.where((c) => c.startsWith('sync')), isEmpty);
  });

  testWidgets('join_rejects_bad_keys_and_non_prio_qr', (tester) async {
    final engine = _engine()
      ..checkKeyFn = (k) {
        if (k == 'prio1:eyJ1Ijoi') {
          throw const PrioException(
            'invalid_input',
            'invalid input: invalid sync key: bad payload',
          );
        }
        return const KeyInfoDto(url: 'http://127.0.0.1:8080');
      };
    final io = FakeDeviceIo();
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.welcome,
      io: io,
    );
    await _open(tester, 'Join with existing key');

    for (final bad in [
      'https://example.com',
      '  ',
      'prio1:eyJ1Ijoi',
      'prio1:',
    ]) {
      await _pasteAndContinue(tester, bad);
      expect(
        find.textContaining("isn't a valid Prio sync key"),
        findsOneWidget,
        reason: 'input "$bad"',
      );
      expect(find.text('Join'), findsNothing);
      if (bad == 'prio1:eyJ1Ijoi') {
        // The core's reason is shown (it never holds key text).
        expect(find.textContaining('bad payload'), findsOneWidget);
      }
    }

    // A QR code that is not a Prio key.
    io.scanned = 'hello';
    await tester.tap(find.text('Scan QR code'));
    await tester.pumpAndSettle();
    expect(find.textContaining("isn't a valid Prio sync key"), findsOneWidget);
    expect(find.text('Join'), findsNothing);

    expect(app.backend.legacyKey, isNull);
    expect(engine.calls, isNot(contains('checkJoin')));
    expect(engine.calls, isNot(contains('sync')));
    expect(engine.calls, isNot(contains('join')));
  });

  testWidgets('join_qr_scan_fills_and_validates', (tester) async {
    final io = FakeDeviceIo()..scanned = _key;
    final engine = _engine();
    await pumpPrio(tester, engine, mode: DeviceMode.welcome, io: io);
    await _open(tester, 'Join with existing key');
    await tester.tap(find.text('Scan QR code'));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('join-server-url')), findsOneWidget);
    expect(engine.calls, isNot(contains('checkJoin')));
  });

  testWidgets('join_scanned_link_fills_both_fields', (tester) async {
    final io = FakeDeviceIo()
      ..scanned =
          'prio://join?server=${Uri.encodeComponent('https://new.example.com/sync')}&key=$_key';
    final engine = _engine();
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.welcome,
      io: io,
    );
    await _open(tester, 'Join with existing key');
    await tester.tap(find.text('Scan QR code'));
    await tester.pumpAndSettle();
    // The link's server, not the one the key was created on.
    expect(find.text('https://new.example.com/sync'), findsOneWidget);
    await tester.tap(find.text('Back'));
    await tester.pumpAndSettle();
    expect(_fieldText(tester, _keyField), _key);
    expect(_fieldText(tester, _serverField), 'https://new.example.com/sync');
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Join'));
    await tester.pumpAndSettle();
    expect(engine.checkJoinArgs.single.server, 'https://new.example.com/sync');
    expect(engine.joinArgs.single.server, 'https://new.example.com/sync');
    expect(app.settings.serverUrl, 'https://new.example.com/sync');
    expect(app.backend.legacyKey, _key);
  });

  testWidgets('join_server_is_required_and_checked', (tester) async {
    // A key whose own server is unknown: nothing fills the field.
    final engine = _engine()..keyInfoResult = const KeyInfoDto(url: '');
    final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _open(tester, 'Join with existing key');
    await _pasteAndContinue(tester, _key);
    expect(find.text('Enter the server address.'), findsOneWidget);
    expect(find.text('Join'), findsNothing);
    await tester.enterText(_serverField, 'tasks.example.com');
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();
    expect(
      find.text(
        "That isn't a valid server address (must start with http:// or "
        'https://).',
      ),
      findsOneWidget,
    );
    expect(find.text('Join'), findsNothing);
    await tester.enterText(_serverField, '  https://tasks.example.com/sync/ ');
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();
    expect(find.text('https://tasks.example.com/sync'), findsOneWidget);
    await tester.tap(find.text('Join'));
    await tester.pumpAndSettle();
    expect(engine.joinArgs.single.server, 'https://tasks.example.com/sync');
    expect(app.settings.serverUrl, 'https://tasks.example.com/sync');
    expect(engine.calls, isNot(contains('probeServer')));
  });

  testWidgets('join_a_typed_server_is_kept', (tester) async {
    final engine = _engine();
    await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _open(tester, 'Join with existing key');
    await tester.enterText(_serverField, 'https://new.example.com/sync');
    await _pasteAndContinue(tester, _key);
    expect(find.text('https://new.example.com/sync'), findsOneWidget);
    expect(find.text('http://127.0.0.1:8080'), findsNothing);
  });

  testWidgets('join_history_mismatch_offers_the_two_way_choice', (
    tester,
  ) async {
    final engine = _engine()
      ..failJoinNext = const PrioException('history_mismatch', 'no');
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.welcome,
      lastClientId: 'client-of-$_key',
    );
    await _joinWith(tester);
    expect(
      find.text(
        "This server's tasks don't match this device's. Choose which to keep.",
      ),
      findsOneWidget,
    );
    // The Settings offer, not the first-join question: no "keep this
    // device's", which would replace other devices' tasks on the server.
    expect(find.textContaining('This key already has tasks'), findsNothing);
    expect(find.text("Keep this device's tasks"), findsNothing);
    expect(find.text('Merge'), findsOneWidget);
    expect(
      find.textContaining(
        "Remove this device's tasks and use the ones from the server.",
      ),
      findsOneWidget,
    );

    // "Use the server's tasks" asks first; Cancel runs nothing.
    await tester.tap(find.text("Use the server's tasks"));
    await tester.pumpAndSettle();
    expect(find.text('Replace the tasks on this device?'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(engine.joinArgs, hasLength(1));
    expect(app.backend.legacyKey, isNull);

    await tester.tap(find.text("Use the server's tasks"));
    await tester.pumpAndSettle();
    await tester.tap(find.text("Replace this device's tasks"));
    await tester.pumpAndSettle();
    expect(engine.joinArgs, hasLength(2));
    expect(engine.joinArgs[0].mode, isNull);
    expect(engine.joinArgs[1].mode, JoinModeDto.keepRemote);
    expect(engine.joinArgs[1].lastClientId, 'client-of-$_key');
    expect(app.settings.mode, DeviceMode.synced);
    expect(app.backend.legacyKey, _key);
  });

  testWidgets('join_history_mismatch_merge_runs_at_once', (tester) async {
    final engine = _engine()
      ..failJoinNext = const PrioException('history_mismatch', 'no');
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.welcome,
      lastClientId: 'client-of-$_key',
    );
    await _joinWith(tester);
    await tester.tap(find.text('Merge'));
    await tester.pumpAndSettle();
    expect(find.text('Replace the tasks on this device?'), findsNothing);
    expect(engine.joinArgs[1].mode, JoinModeDto.merge);
    expect(app.settings.mode, DeviceMode.synced);
  });

  testWidgets('join_shows_server_url_before_joining', (tester) async {
    final engine = _engine()
      ..keyInfoResult = const KeyInfoDto(url: 'https://prio.example/sync');
    await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _open(tester, 'Join with existing key');
    await _pasteAndContinue(tester, _key);
    expect(find.text('https://prio.example/sync'), findsOneWidget);
    expect(find.text('Join'), findsOneWidget);
    expect(engine.calls, isNot(contains('checkJoin')));
    expect(engine.calls, isNot(contains('join')));
    await tester.tap(find.text('Join'));
    await tester.pumpAndSettle();
    expect(engine.calls, containsAllInOrder(['checkJoin', 'join']));
  });

  testWidgets('join_offline_inline_and_no_store', (tester) async {
    final engine = _engine()..failNext = _unreachable();
    final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _joinWith(tester);
    expect(
      find.textContaining("Couldn't reach the sync server"),
      findsOneWidget,
    );
    expect(find.text('Retry'), findsOneWidget);
    expect(engine.calls, isNot(contains('join')));
    expect(app.backend.legacyKey, isNull);
    expect(app.settings.mode, DeviceMode.welcome);
    expect(app.settings.lastClientId, isNull);

    // Retry repeats the check and, now reachable, joins.
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(engine.checkJoinArgs, hasLength(2));
    expect(app.backend.legacyKey, _key);
    expect(app.settings.mode, DeviceMode.synced);
  });

  for (final c in [
    ('Merge', JoinModeDto.merge),
    ("Keep this device's tasks", JoinModeDto.keepLocal),
    ("Keep the server's tasks", JoinModeDto.keepRemote),
  ]) {
    testWidgets('join_ask_dialog_modes: ${c.$1}', (tester) async {
      final engine = _engine()..joinCheckResult = _ask;
      final app = await pumpPrio(
        tester,
        engine,
        mode: DeviceMode.welcome,
        lastClientId: 'old-id',
      );
      await _joinWith(tester);
      expect(
        find.text(
          'This key already has tasks. What should happen to the tasks on '
          'this device?',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text(c.$1));
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      if (c.$2 == JoinModeDto.keepLocal) {
        expect(find.text('Replace the tasks on the server?'), findsOneWidget);
        expect(engine.calls, isNot(contains('join')));
        await tester.tap(find.text('Replace server tasks'));
        await tester.pumpAndSettle();
      }
      expect(engine.joinArgs, hasLength(1));
      expect(engine.joinArgs.single.mode, c.$2);
      expect(engine.joinArgs.single.lastClientId, 'old-id');
      expect(app.backend.legacyKey, _key);
      expect(app.settings.mode, DeviceMode.synced);
      expect(app.settings.lastClientId, 'client-of-$_key');
      expect(app.sync.lastSynced, testNow);
      expect(find.text('My Tasks'), findsWidgets); // Home
    });
  }

  testWidgets('join_ask_dialog_cancel_stores_nothing', (tester) async {
    final engine = _engine()..joinCheckResult = _ask;
    final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _joinWith(tester);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(engine.calls, isNot(contains('join')));
    expect(app.backend.legacyKey, isNull);
    expect(app.settings.mode, DeviceMode.welcome);
    expect(app.settings.lastClientId, isNull);

    // Declining the KeepLocal confirmation goes back to the question.
    await tester.tap(find.text('Join'));
    await tester.pumpAndSettle();
    await tester.tap(find.text("Keep this device's tasks"));
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.text('Replace the tasks on the server?'), findsNothing);
    expect(find.textContaining('This key already has tasks'), findsOneWidget);
    expect(engine.calls, isNot(contains('join')));
    expect(app.backend.legacyKey, isNull);
  });

  testWidgets('join_failure_keeps_previous_mode_no_key', (tester) async {
    final engine = _engine()
      ..joinCheckResult = _ask
      ..failJoinNext = _unreachable();
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.local,
      lastClientId: 'old-id',
    );
    // Turn on sync from Settings: the same flow.
    await tester.tap(find.byIcon(Icons.settings_outlined));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Turn on sync'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Join with existing key'));
    await tester.pumpAndSettle();
    await _pasteAndContinue(tester, _key);
    await tester.tap(find.text('Join'));
    await tester.pumpAndSettle();
    await tester.tap(find.text("Keep the server's tasks"));
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();

    expect(
      find.textContaining("Couldn't reach the sync server"),
      findsOneWidget,
    );
    expect(app.settings.mode, DeviceMode.local);
    expect(app.backend.legacyKey, isNull);
    expect(app.settings.lastClientId, 'old-id');

    // Retry passes the same mode and lastClientId, without asking again.
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(engine.joinArgs, hasLength(2));
    expect(engine.joinArgs[1].mode, JoinModeDto.keepRemote);
    expect(engine.joinArgs[1].lastClientId, 'old-id');
    expect(engine.joinArgs[1].key, engine.joinArgs[0].key);
    expect(engine.checkJoinArgs, hasLength(1));
    expect(app.settings.mode, DeviceMode.synced);
    expect(app.backend.legacyKey, _key);
    // From Settings, finishing goes back to Settings.
    expect(find.text('Settings'), findsOneWidget);
  });

  for (final (kind, text) in [
    ('unknown_account', "This server doesn't have your account"),
    (
      'history_mismatch',
      "This server's tasks don't match this device's. Choose which to keep.",
    ),
  ]) {
    testWidgets('join_$kind has its own words', (tester) async {
      final engine = _engine()..failNext = PrioException(kind, 'no');
      final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
      await _joinWith(tester);
      expect(find.text(text), findsOneWidget);
      expect(app.backend.legacyKey, isNull);
    });

    testWidgets('create_$kind has its own words', (tester) async {
      final engine = _engine()
        ..generatedKey = 'prio1:generatedkey'
        ..failSyncNext = PrioException(kind, 'no');
      final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
      await _open(tester, 'Create new key');
      await _createKey(tester);
      await tester.tap(find.text("I've saved it"));
      await tester.pump();
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(find.text(text), findsOneWidget);
      expect(app.backend.legacyKey, isNull);
    });
  }

  testWidgets('create_offline_stores_nothing', (tester) async {
    final engine = _engine()
      ..generatedKey = 'prio1:generatedkey'
      ..failSyncNext = _unreachable();
    final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _open(tester, 'Create new key');
    // No default server: it is required.
    await tester.tap(find.text('Create key'));
    await tester.pumpAndSettle();
    expect(find.text('Enter the server address.'), findsOneWidget);
    expect(engine.calls.where((c) => c.startsWith('generateKey')), isEmpty);
    await _createKey(tester, ' https://tasks.example.com/sync/ ');
    expect(
      engine.calls,
      contains('generateKey:https://tasks.example.com/sync'),
    );
    expect(
      find.textContaining("Save this key in your password manager"),
      findsOneWidget,
    );
    expect(find.text('prio1:generatedkey'), findsOneWidget);
    await tester.tap(find.text("I've saved it"));
    await tester.pump();
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();

    expect(
      find.textContaining("Couldn't reach the sync server"),
      findsOneWidget,
    );
    expect(app.backend.legacyKey, isNull);
    expect(app.settings.mode, DeviceMode.welcome);
    expect(app.settings.lastClientId, isNull);

    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(app.backend.legacyKey, 'prio1:generatedkey');
    expect(app.settings.serverUrl, 'https://tasks.example.com/sync');
    expect(engine.syncServers.last, 'https://tasks.example.com/sync');
    expect(app.settings.mode, DeviceMode.synced);
    expect(app.settings.lastClientId, 'client-of-prio1:generatedkey');
    expect(find.text('My Tasks'), findsWidgets);
  });

  testWidgets('key_never_logged', (tester) async {
    final lines = <String>[];
    final errors = <String>[];
    final oldPrint = debugPrint;
    final oldOnError = FlutterError.onError;
    debugPrint = (m, {wrapWidth}) => lines.add(m ?? '');
    FlutterError.onError = (d) => errors.add(d.toString());

    const created = 'prio1:createdsecret';
    final engine = _engine()
      ..generatedKey = created
      ..joinCheckResult = _ask
      ..failJoinNext = const PrioException('sync_rejected', 'rejected');
    try {
      await runZoned(
        () async {
          final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
          // Join: first a failure, then success.
          await _joinWith(tester);
          await tester.tap(find.text('Merge'));
          await tester.tap(find.text('Continue'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Retry'));
          await tester.pumpAndSettle();
          expect(app.settings.mode, DeviceMode.synced);

          // Settings: show the key, then turn sync off and create a new key.
          await tester.tap(find.byIcon(Icons.settings_outlined));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Show key'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Hide key'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Turn off sync on this device'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Turn off sync'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Turn on sync'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Create new key'));
          await tester.pumpAndSettle();
          await _createKey(tester);
          await tester.tap(find.text("I've saved it"));
          await tester.pump();
          engine.failSyncNext = _unreachable();
          await tester.tap(find.text('Continue'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Retry'));
          await tester.pumpAndSettle();
          expect(app.backend.legacyKey, created);
        },
        zoneSpecification: ZoneSpecification(
          print: (self, parent, zone, line) => lines.add(line),
        ),
      );
    } finally {
      debugPrint = oldPrint;
      FlutterError.onError = oldOnError;
    }
    expect(errors, isEmpty);
    for (final out in [...lines, ...errors]) {
      expect(out, isNot(contains('prio1:')));
      expect(out, isNot(contains(_key.substring(6))));
    }
  });

  Future<void> openSettings(WidgetTester tester) async {
    await tester.tap(find.byIcon(Icons.settings_outlined));
    await tester.pumpAndSettle();
  }

  testWidgets('join_sets_last_synced', (tester) async {
    final engine = _engine();
    final app = await pumpPrio(tester, engine, mode: DeviceMode.local);
    await openSettings(tester);
    await tester.tap(find.text('Turn on sync'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Join with existing key'));
    await tester.pumpAndSettle();
    await _pasteAndContinue(tester, _key);
    await tester.tap(find.text('Join'));
    await tester.pumpAndSettle();
    expect(find.text('Settings'), findsOneWidget);
    expect(app.sync.status, SyncStatus.idle);
    expect(find.text('Up to date'), findsOneWidget);
    expect(find.text('Last synced just now'), findsOneWidget);
    expect(find.text('Not synced yet'), findsNothing);
  });

  testWidgets('create_sets_last_synced', (tester) async {
    final engine = _engine();
    final app = await pumpPrio(tester, engine, mode: DeviceMode.local);
    await openSettings(tester);
    await tester.tap(find.text('Turn on sync'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Create new key'));
    await tester.pumpAndSettle();
    await _createKey(tester);
    await tester.tap(find.text("I've saved it"));
    await tester.pump();
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();
    expect(find.text('Settings'), findsOneWidget);
    expect(app.sync.status, SyncStatus.idle);
    expect(find.text('Last synced just now'), findsOneWidget);
    expect(find.text('Not synced yet'), findsNothing);
  });

  testWidgets('back_while_joining_is_blocked', (tester) async {
    final engine = _engine();
    final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _open(tester, 'Join with existing key');
    await _pasteAndContinue(tester, _key);
    engine.gate = Completer<void>();
    await tester.tap(find.text('Join'));
    await tester.pump();
    await tester.pump();
    const joining =
        'Downloading your tasks… This can take a few seconds for a large '
        'account.';
    expect(find.text(joining), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    await tester.binding.handlePopRoute();
    // The spinner never settles.
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text(joining), findsOneWidget); // still here
    engine.gate!.complete();
    await tester.pumpAndSettle();
    expect(app.settings.mode, DeviceMode.synced);
    expect(app.backend.legacyKey, _key);
    expect(find.text('My Tasks'), findsWidgets);
  });

  testWidgets('back_while_creating_is_blocked', (tester) async {
    final engine = _engine()..generatedKey = 'prio1:generatedkey';
    final app = await pumpPrio(tester, engine, mode: DeviceMode.welcome);
    await _open(tester, 'Create new key');
    await _createKey(tester);
    await tester.tap(find.text("I've saved it"));
    await tester.pump();
    engine.gate = Completer<void>();
    await tester.tap(find.text('Continue'));
    await tester.pump();
    await tester.pump();
    expect(find.text('Setting up sync…'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Setting up sync…'), findsOneWidget);
    engine.gate!.complete();
    await tester.pumpAndSettle();
    expect(app.settings.mode, DeviceMode.synced);
    expect(app.backend.legacyKey, 'prio1:generatedkey');
  });
}
