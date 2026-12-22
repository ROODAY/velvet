import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/background/background.dart';
import 'package:velvet/src/push/push_service.dart';
import 'package:velvet/src/reminders/reminder_scheduler.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;

import '../support/fake_engine.dart';
import '../support/fake_push.dart';
import '../support/fake_reminders.dart';
import '../support/fakes.dart';

const _server = 'https://velvet.example.com';
const _info = ServerInfoDto(
  signup: 'open',
  smtp: false,
  emailConfirmation: false,
  version: 'fake',
  push: true,
  vapidPublicKey: 'vapid-key',
);

class _Rig {
  final engine = FakeEngineApi();
  late final AppSettings settings;
  late final SecretStore secrets;
  late final BackgroundContext context;
  final notifier = FakeNotifier();

  Future<BackgroundContext> open() async => context;
}

Future<_Rig> _rig({int? lastPushRegister}) async {
  SharedPreferences.setMockInitialValues({
    'mode': 'synced',
    'account': const AccountRecord(
      email: 'me@example.com',
      clientId: 'c',
      keyFormat: 2,
    ).encode(),
    'serverUrl': _server,
    'lastClientId': 'c',
    'lastMoveCheck': DateTime.now()
        .subtract(const Duration(hours: 1))
        .millisecondsSinceEpoch,
    'lastPushRegister': ?lastPushRegister,
  });
  final r = _Rig();
  r.settings = await AppSettings.load();
  r.secrets = SecretStore(
    MemorySecretBackend({
      'session': 'tok',
      'encryptionKey': 'key',
      'push':
          '{"endpoint":"https://push.example.com/x","p256dh":"p","auth":"a"}',
    }),
  );
  r.engine.serverInfoResult = _info;
  r.context = BackgroundContext(
    r.engine,
    r.settings,
    r.secrets,
    ReminderScheduler(
      r.engine,
      r.settings,
      r.notifier,
      FakeClock(DateTime.now()),
      policy: FakePolicy.byTime(),
    ),
  );
  return r;
}

int _hoursAgo(int h) =>
    DateTime.now().subtract(Duration(hours: h)).millisecondsSinceEpoch;

void main() {
  setUpAll(() {
    tzdata.initializeTimeZones();
    tz.setLocalLocation(tz.UTC);
  });

  test('a push in the foreground syncs through the controller', () async {
    final r = await _rig();
    final sync = SyncController(
      r.engine,
      r.settings,
      r.secrets,
      FakeClock(DateTime.now()),
    );
    var background = 0;
    final port = FakeUnifiedPush(defaultPackage: 'io.ntfy');
    final push = PushService(
      engine: r.engine,
      settings: r.settings,
      secrets: r.secrets,
      platform: FakePlatformInfo(),
      port: port,
      onForegroundPush: () => sync.syncNow(reason: 'push'),
      onBackgroundPush: () async => background++,
    )..foreground = true;
    await push.start();
    port.deliverMessage();
    await pumpEventQueue();
    expect(r.engine.callsTo('syncSession'), hasLength(1));
    expect(background, 0);
    sync.dispose();
  });

  test('a push in the background runs the background path', () async {
    final r = await _rig();
    var foreground = 0;
    var background = 0;
    final port = FakeUnifiedPush(defaultPackage: 'io.ntfy');
    final push = PushService(
      engine: r.engine,
      settings: r.settings,
      secrets: r.secrets,
      platform: FakePlatformInfo(),
      port: port,
      onForegroundPush: () async => foreground++,
      onBackgroundPush: () async => background++,
    );
    await push.start();
    port.deliverMessage();
    await pumpEventQueue();
    expect(foreground, 0);
    expect(background, 1);
  });

  test('runPushSync replays actions, syncs, then replans', () async {
    final r = await _rig();
    await runPushSync(open: r.open);
    expect(r.engine.callsTo('syncSession'), hasLength(1));
    expect(r.engine.reminderArgs, isNotEmpty);
    final names = r.engine.calls;
    expect(
      names.indexOf('syncSession'),
      lessThan(names.indexWhere((c) => c.startsWith('reminders:'))),
    );
  });

  test('the background entry point runs the push sync on a message', () async {
    final port = FakeUnifiedPush();
    var syncs = 0;
    await runPushBackgroundEntry(port: port, sync: () async => syncs++);
    port.deliverMessage();
    await pumpEventQueue();
    expect(syncs, 1);
  });

  test("a push while the worker runs doesn't start a second sync", () async {
    final r = await _rig();
    final gate = Completer<BackgroundContext>();
    final worker = runSyncTask(open: () => gate.future);
    var pushOpened = 0;
    await runPushSync(
      open: () async {
        pushOpened++;
        return r.context;
      },
    );
    expect(pushOpened, 0);
    gate.complete(r.context);
    await worker;
    expect(r.engine.callsTo('syncSession'), hasLength(1));
    // Once the worker is done, a push runs again.
    await runPushSync(open: r.open);
    expect(r.engine.callsTo('syncSession'), hasLength(2));
  });

  test('two pushes at once run one sync', () async {
    final r = await _rig();
    final gate = Completer<BackgroundContext>();
    final first = runPushSync(open: () => gate.future);
    await runPushSync(open: r.open);
    gate.complete(r.context);
    await first;
    expect(r.engine.callsTo('syncSession'), hasLength(1));
  });

  test('the worker refreshes the registration at most daily', () async {
    final r = await _rig(lastPushRegister: _hoursAgo(25));
    await runSyncTask(open: r.open);
    expect(r.engine.callsTo('pushRegister'), hasLength(1));
    // Just registered: the next run leaves it.
    await runSyncTask(open: r.open);
    expect(r.engine.callsTo('pushRegister'), hasLength(1));
  });

  test('the worker leaves a fresh registration alone', () async {
    final r = await _rig(lastPushRegister: _hoursAgo(1));
    await runSyncTask(open: r.open);
    expect(r.engine.callsTo('pushRegister'), isEmpty);
  });

  test('the end of an occurrence replans without a request', () async {
    final r = await _rig();
    await runReplanTask(open: r.open);
    expect(r.engine.callsTo('syncSession'), isEmpty);
    expect(r.engine.reminderArgs, hasLength(1));
  });
}
