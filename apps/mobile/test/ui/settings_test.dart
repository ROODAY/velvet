import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:prio/src/ui/device_io.dart';
import 'package:prio/src/ui/onboarding/key_display.dart';
import 'package:prio/src/ui/settings/settings_screen.dart';
import 'package:qr_flutter/qr_flutter.dart';

import '../support/fake_engine.dart';
import '../support/fake_io.dart';
import '../support/pump_app.dart';

const _secret = 'prio1:secretsecretsecret';

FakeEngineApi _engine() {
  final mine = summary('My Tasks', open: 0);
  return FakeEngineApi()
    ..listsResult = [mine]
    ..views[mine.key] = view(mine);
}

Future<void> _openSettings(WidgetTester tester) async {
  await tester.tap(find.byIcon(Icons.settings_outlined));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('local_mode_shows_turn_on_sync_and_no_sync_ui', (tester) async {
    final engine = _engine();
    await pumpPrio(tester, engine, mode: DeviceMode.local);
    await _openSettings(tester);
    expect(find.text('Turn on sync'), findsOneWidget);
    expect(find.text('Sync now'), findsNothing);
    expect(find.text('Show key'), findsNothing);
    expect(find.text('Turn off sync on this device'), findsNothing);
    expect(find.textContaining('Offline'), findsNothing);
    expect(find.textContaining('no key'), findsNothing);
    expect(engine.calls.where((c) => c.startsWith('sync')), isEmpty);
    // The rest is there in the brief's order.
    final ys = [
      for (final t in [
        'Reminder time for tasks without a time',
        'Theme',
        'Import Google Tasks',
        'Export',
        'Permissions',
      ])
        tester.getTopLeft(find.text(t)).dy,
    ];
    expect(ys, orderedEquals([...ys]..sort()));
  });

  testWidgets('synced_shows_status_last_synced_and_sync_now', (tester) async {
    final engine = _engine();
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.synced,
      syncKey: _secret,
    );
    await _openSettings(tester);
    expect(find.text('Up to date'), findsOneWidget);
    expect(find.text('Not synced yet'), findsOneWidget);
    await tester.tap(find.text('Sync now'));
    await tester.pumpAndSettle();
    expect(engine.calls, contains('sync'));
    expect(app.sync.status, SyncStatus.idle);
    expect(find.textContaining('Last synced'), findsOneWidget);
  });

  testWidgets('offline_status_is_not_an_error', (tester) async {
    final engine = _engine();
    await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.synced,
      syncKey: _secret,
      status: SyncStatus.offline,
    );
    await _openSettings(tester);
    expect(find.text('Offline'), findsOneWidget);
  });

  testWidgets('key_shown_only_on_tap_with_warning', (tester) async {
    await pumpPrio(
      tester,
      _engine(),
      mode: DeviceMode.synced,
      syncKey: _secret,
    );
    await _openSettings(tester);
    expect(find.textContaining('prio1:'), findsNothing);
    expect(find.textContaining('password manager'), findsNothing);
    expect(find.byType(QrImageView), findsNothing);

    await tester.tap(find.text('Show key'));
    await tester.pumpAndSettle();
    expect(find.text(_secret), findsOneWidget);
    expect(find.textContaining('password manager'), findsOneWidget);
    expect(find.byType(QrImageView), findsOneWidget);
    expect(find.text('Copy'), findsOneWidget);

    await tester.tap(find.text('Hide key'));
    await tester.pumpAndSettle();
    expect(find.textContaining('prio1:'), findsNothing);
  });

  testWidgets('turn_off_sync_keeps_tasks_and_last_client_id', (tester) async {
    final engine = _engine();
    final app = await pumpPrio(
      tester,
      engine,
      mode: DeviceMode.synced,
      syncKey: _secret,
      lastClientId: 'acct-1',
    );
    await _openSettings(tester);
    await tester.tap(find.text('Turn off sync on this device'));
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Tasks stay on this device and on the server. This device stops '
        'syncing until you turn sync on again with your key.',
      ),
      findsOneWidget,
    );
    // Cancel changes nothing.
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(app.settings.mode, DeviceMode.synced);
    expect(app.backend.legacyKey, _secret);

    await tester.tap(find.text('Turn off sync on this device'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Turn off sync'));
    await tester.pumpAndSettle();
    expect(app.settings.mode, DeviceMode.local);
    expect(app.backend.legacyKey, isNull);
    expect(app.settings.lastClientId, 'acct-1');
    expect(engine.commands, isEmpty); // no task was touched
    expect(find.text('Turn on sync'), findsOneWidget);
  });

  testWidgets('reminder_time_and_theme', (tester) async {
    final app = await pumpPrio(tester, _engine());
    await _openSettings(tester);
    expect(find.text('9:00 AM'), findsOneWidget);
    await tester.tap(find.text('Reminder time for tasks without a time'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Off'));
    await tester.pumpAndSettle();
    expect(app.settings.reminderMinutes, isNull);
    expect(find.text('Off'), findsOneWidget);

    await tester.tap(find.text('Theme'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Dark'));
    await tester.pumpAndSettle();
    expect(app.settings.theme, ThemeChoice.dark);
  });

  testWidgets('permissions_row_calls_hook', (tester) async {
    var taps = 0;
    await pumpPrio(
      tester,
      _engine(),
      hooks: AppHooks(onOpenPermissions: () => taps++),
    );
    await _openSettings(tester);
    await tester.tap(find.text('Permissions'));
    await tester.pump();
    expect(taps, 1);
  });

  testWidgets('export_shares_json', (tester) async {
    final io = FakeDeviceIo();
    final engine = _engine()
      ..execResult = const CommandOutputDto.export_('{"lists":[]}');
    await pumpPrio(tester, engine, io: io);
    await _openSettings(tester);
    await tester.tap(find.text('Export'));
    await tester.pumpAndSettle();
    expect(engine.commands.single, const CommandDto.exportJson());
    expect(io.shared, hasLength(1));
    expect(io.shared.single.name, 'prio-export-2026-12-04.json');
    expect(io.shared.single.json, '{"lists":[]}');
  });

  testWidgets('export_failure_shows_note', (tester) async {
    final io = FakeDeviceIo();
    final engine = _engine()..failNext = const PrioException('storage', 'x');
    await pumpPrio(tester, engine, io: io);
    await _openSettings(tester);
    await tester.tap(find.text('Export'));
    await tester.pumpAndSettle();
    expect(find.text("Couldn't export"), findsOneWidget);
    expect(io.shared, isEmpty);
  });

  testWidgets('import_reports_counts', (tester) async {
    final io = FakeDeviceIo()..picked = '{"items":[]}';
    final engine = _engine()
      ..execResult = const CommandOutputDto.import_(
        ImportReportDto(
          listsCreated: 1,
          tasksCreated: 2,
          tasksUpdated: 0,
          skipped: 3,
          repeats: ['A', 'B'],
        ),
      );
    await pumpPrio(tester, engine, io: io);
    await _openSettings(tester);
    await tester.tap(find.text('Import Google Tasks'));
    await tester.pumpAndSettle();
    expect(
      engine.commands.single,
      const CommandDto.importGoogle(json: '{"items":[]}'),
    );
    expect(
      find.text(
        '1 list created, 2 tasks created, 0 tasks updated, 3 skipped\n'
        'Re-create these repeats by hand: A, B',
      ),
      findsOneWidget,
    );
  });

  test('importReportText_without_repeats_is_just_the_summary', () {
    expect(
      importReportText(
        const ImportReportDto(
          listsCreated: 1,
          tasksCreated: 2,
          tasksUpdated: 0,
          skipped: 3,
          repeats: [],
        ),
      ),
      '1 list created, 2 tasks created, 0 tasks updated, 3 skipped',
    );
  });

  testWidgets('import_cancelled_and_failed', (tester) async {
    final io = FakeDeviceIo();
    final engine = _engine();
    await pumpPrio(tester, engine, io: io);
    await _openSettings(tester);
    await tester.tap(find.text('Import Google Tasks'));
    await tester.pumpAndSettle();
    expect(engine.commands, isEmpty); // picker backed out

    io.picked = 'not json';
    engine.failNext = const PrioException('invalid_input', 'bad json');
    await tester.tap(find.text('Import Google Tasks'));
    await tester.pumpAndSettle();
    expect(find.text("Couldn't import that file"), findsOneWidget);
  });

  group('server', () {
    const newServer = 'https://new.example.com/sync';

    Future<TestApp> openSynced(
      WidgetTester tester,
      FakeEngineApi engine, {
      SyncStatus? status,
    }) async {
      final app = await pumpPrio(
        tester,
        engine,
        mode: DeviceMode.synced,
        syncKey: _secret,
        status: status,
      );
      await _openSettings(tester);
      return app;
    }

    Future<void> check(WidgetTester tester, String address) async {
      await tester.tap(find.text('Change'));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('server-field')),
        address,
      );
      await tester.tap(find.text('Check'));
      await tester.pumpAndSettle();
    }

    FilledButton button(WidgetTester tester, String label) =>
        tester.widget<FilledButton>(find.widgetWithText(FilledButton, label));

    testWidgets('the Server row shows the setting', (tester) async {
      await openSynced(tester, _engine());
      expect(find.text('Server'), findsOneWidget);
      expect(find.text(testServer), findsOneWidget);
      expect(find.text('Change'), findsOneWidget);
    });

    testWidgets('Check shows the words for each answer', (tester) async {
      final engine = _engine();
      await openSynced(tester, engine);
      for (final (probe, words) in [
        (ServerProbeDto.hasData, "This server has your account's data."),
        (
          ServerProbeDto.noData,
          'No Prio data for your account at this address.',
        ),
        (ServerProbeDto.refused, 'This server refuses your account.'),
        (
          ServerProbeDto.notASyncServer,
          "That address isn't a Prio sync server.",
        ),
        (ServerProbeDto.unreachable, "Couldn't reach that address."),
      ]) {
        engine.probeResult = (_) => probe;
        await check(tester, '$newServer/');
        expect(find.text(words), findsOneWidget, reason: '$probe');
        expect(engine.probedServers.last, newServer, reason: 'normalized');
        await tester.tap(find.text('Cancel'));
        await tester.pumpAndSettle();
      }
    });

    testWidgets('has data: Save switches and syncs there', (tester) async {
      final engine = _engine();
      final app = await openSynced(tester, engine);
      await check(tester, newServer);
      expect(
        find.text("Upload this device's tasks to this server"),
        findsNothing,
      );
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(app.settings.serverUrl, newServer);
      expect(engine.syncServers.last, newServer);
      expect(find.text(newServer), findsOneWidget);
    });

    testWidgets('unreachable leaves the setting unchanged', (tester) async {
      final engine = _engine()..probeResult = (_) => ServerProbeDto.unreachable;
      final app = await openSynced(tester, engine);
      await check(tester, 'http://127.0.0.1:9/sync');
      expect(find.text("Couldn't reach that address."), findsOneWidget);
      expect(button(tester, 'Save').onPressed, isNull);
      // Editing clears the answer.
      await tester.enterText(
        find.byKey(const ValueKey('server-field')),
        'http://127.0.0.1:9/syn',
      );
      await tester.pump();
      expect(find.text("Couldn't reach that address."), findsNothing);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(app.settings.serverUrl, testServer);
      expect(find.text(testServer), findsOneWidget);
      expect(engine.syncServers, isEmpty);
    });

    testWidgets('a bad address says why and asks nothing', (tester) async {
      final engine = _engine();
      await openSynced(tester, engine);
      await check(tester, 'tasks.example.com');
      expect(
        find.text(
          "That isn't a valid server address (must start with http:// or "
          'https://).',
        ),
        findsOneWidget,
      );
      expect(engine.probedServers, isEmpty);
    });

    testWidgets('no data offers only the upload', (tester) async {
      final engine = _engine()..probeResult = (_) => ServerProbeDto.noData;
      final app = await openSynced(tester, engine);
      await check(tester, newServer);
      expect(
        find.text('No Prio data for your account at this address.'),
        findsOneWidget,
      );
      expect(find.text('Save'), findsNothing);
      await tester.tap(find.text("Upload this device's tasks to this server"));
      await tester.pumpAndSettle();
      expect(engine.uploadServers, [newServer]);
      expect(app.settings.serverUrl, newServer);
      expect(find.text('Server address'), findsNothing); // closed
      expect(app.sync.status, SyncStatus.idle);
    });

    testWidgets('a failed upload keeps the new server with the upload '
        'pending and offers only a retry', (tester) async {
      var probes = 0;
      final engine = _engine()
        ..probeResult = ((_) =>
            probes++ == 0 ? ServerProbeDto.noData : ServerProbeDto.hasData)
        ..failUploadNext = const PrioException(
          'invalid_input',
          'invalid input: this server already has data for your account',
        );
      final app = await openSynced(tester, engine);
      await check(tester, newServer);
      await tester.tap(find.text("Upload this device's tasks to this server"));
      await tester.pumpAndSettle();
      // What the server says now, never the core's message.
      expect(find.text("This server has your account's data."), findsOneWidget);
      expect(find.textContaining('already has data'), findsNothing);
      expect(
        find.text("Couldn't upload this device's tasks. Try again."),
        findsOneWidget,
      );
      expect(app.settings.serverUrl, newServer);
      expect(app.settings.pendingUpload, isTrue);
      // No Save over a possibly rebuilt replica: only the retry.
      expect(find.text('Save'), findsNothing);
      expect(
        find.text("Upload this device's tasks to this server"),
        findsOneWidget,
      );
      // A new Check of the same address still offers no Save.
      await tester.tap(find.text('Check'));
      await tester.pumpAndSettle();
      expect(button(tester, 'Save').onPressed, isNull);
      expect(engine.syncServers, isEmpty);
    });

    testWidgets('the history-mismatch offer: Merge at once', (tester) async {
      final engine = _engine()
        ..failSyncNext = const PrioException('history_mismatch', 'no');
      final app = await openSynced(tester, engine);
      await tester.tap(find.text('Sync now'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          "This server's tasks don't match this device's. Choose which to "
          'keep.',
        ),
        findsOneWidget,
      );
      expect(
        find.textContaining(
          "Remove this device's tasks and use the ones from the server.",
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Merge'));
      await tester.pumpAndSettle();
      expect(engine.joinArgs.single.mode, JoinModeDto.merge);
      expect(engine.joinArgs.single.server, testServer);
      expect(engine.joinArgs.single.lastClientId, 'client-of-$_secret');
      expect(app.sync.status, SyncStatus.idle);
      expect(find.text('Merge'), findsNothing);
    });

    testWidgets("the history-mismatch offer: the server's tasks ask first", (
      tester,
    ) async {
      final engine = _engine()
        ..failSyncNext = const PrioException('history_mismatch', 'no');
      final app = await openSynced(tester, engine);
      await tester.tap(find.text('Sync now'));
      await tester.pumpAndSettle();
      await tester.tap(find.text("Use the server's tasks"));
      await tester.pumpAndSettle();
      expect(find.text('Replace the tasks on this device?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(engine.joinArgs, isEmpty);
      expect(find.text("Use the server's tasks"), findsOneWidget);

      // A background sync flips the status meanwhile: the offer stays.
      await tester.tap(find.text("Use the server's tasks"));
      await tester.pumpAndSettle();
      app.sync.status = SyncStatus.syncing;
      app.sync.notifyListeners();
      await tester.pumpAndSettle();
      expect(find.text('Replace the tasks on this device?'), findsOneWidget);
      await tester.tap(find.text("Replace this device's tasks"));
      await tester.pumpAndSettle();
      expect(engine.joinArgs.single.mode, JoinModeDto.keepRemote);
      expect(app.sync.status, SyncStatus.idle);
    });

    testWidgets('an unfinished upload: its words, then retry or the '
        "server's tasks", (tester) async {
      const target = 'https://new.example.com/sync';
      final engine = _engine()
        ..pendingUploadResult = target
        ..failSyncNext = const PrioException('upload_pending', 'pending');
      final app = await openSynced(tester, engine);
      await tester.tap(find.text('Sync now'));
      await tester.pumpAndSettle();
      expect(
        find.text(
          "This device's upload to new.example.com hasn't finished. Retry "
          "it, or use the server's tasks.",
        ),
        findsOneWidget,
      );
      expect(find.text('Merge'), findsNothing);
      expect(find.text("Use the server's tasks"), findsOneWidget);
      await tester.tap(find.text('Retry the upload'));
      await tester.pumpAndSettle();
      expect(engine.uploadServers, [target]);
      expect(app.settings.serverUrl, target);
      expect(app.sync.status, SyncStatus.idle);
      expect(find.text('Retry the upload'), findsNothing);
    });

    testWidgets('unknown account has its words', (tester) async {
      await openSynced(tester, _engine(), status: SyncStatus.unknownAccount);
      expect(
        find.text('This server has no tasks for your account.'),
        findsOneWidget,
      );
    });

    testWidgets('the moved notice shows once, on the next open', (
      tester,
    ) async {
      final app = await pumpPrio(
        tester,
        _engine(),
        mode: DeviceMode.synced,
        syncKey: _secret,
      );
      app.settings.movedNotice = 'new.example.com';
      await _openSettings(tester);
      const text =
          'Your server moved to new.example.com. Prio now syncs there.';
      expect(find.text(text), findsOneWidget);
      expect(app.settings.movedNotice, isNull);
      await tester.pageBack();
      await tester.pumpAndSettle();
      await _openSettings(tester);
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      expect(find.text(text), findsNothing);
    });

    testWidgets('Show key shows the server, and the QR is the join link', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      await openSynced(tester, _engine());
      await tester.tap(find.text('Show key'));
      await tester.pumpAndSettle();
      expect(find.text('Server: $testServer'), findsOneWidget);
      expect(
        tester.widget<KeyDisplay>(find.byType(KeyDisplay)).qrData,
        'prio://join?server=${Uri.encodeComponent(testServer)}&key=$_secret',
      );
      expect(find.byType(QrImageView), findsOneWidget);
      expect(
        find.bySemanticsLabel(RegExp('QR code to join this account')),
        findsOneWidget,
      );
      semantics.dispose();
    });
  });
}
