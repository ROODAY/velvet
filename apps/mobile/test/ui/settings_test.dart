import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/settings.dart';
import 'package:prio/src/state/sync_controller.dart';
import 'package:prio/src/ui/device_io.dart';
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
    expect(app.backend.value, _secret);

    await tester.tap(find.text('Turn off sync on this device'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Turn off sync'));
    await tester.pumpAndSettle();
    expect(app.settings.mode, DeviceMode.local);
    expect(app.backend.value, isNull);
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
}
