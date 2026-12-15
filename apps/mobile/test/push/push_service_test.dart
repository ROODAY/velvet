import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/account_service.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/push/push_service.dart';
import 'package:velvet/src/push/unified_push_port.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fake_push.dart';
import '../support/fakes.dart';

const _server = 'https://velvet.example.com';
const _endpoint = PushEndpointData(
  'https://push.example.com/abc',
  pubKey: 'pub-key_',
  auth: 'auth-key_',
);

const _withPush = ServerInfoDto(
  signup: 'open',
  smtp: false,
  emailConfirmation: false,
  version: 'fake',
  push: true,
  vapidPublicKey: 'vapid-key',
);

class _Rig {
  final FakeEngineApi engine = FakeEngineApi();
  late final AppSettings settings;
  late final MemorySecretBackend backend;
  late final SecretStore secrets;
  late final FakeUnifiedPush port;
  late final FakeClock clock;
  late final PushService service;

  List<FakeCall> get registers => engine.callsTo('pushRegister');
  List<FakeCall> get unregisters => engine.callsTo('pushUnregister');
}

Future<_Rig> _rig({
  List<String> installed = const [],
  String? defaultPackage,
  bool synced = true,
  bool signedIn = true,
  bool instantSync = true,
  ServerInfoDto info = _withPush,
}) async {
  SharedPreferences.setMockInitialValues({
    'mode': synced ? 'synced' : 'local',
    if (synced)
      'account': const AccountRecord(
        email: 'me@example.com',
        clientId: 'c',
        keyFormat: 2,
      ).encode(),
    if (synced) 'serverUrl': _server,
    'instantSync': instantSync,
  });
  final r = _Rig();
  r.settings = await AppSettings.load();
  r.backend = MemorySecretBackend({if (signedIn) 'session': 'tok'});
  r.secrets = SecretStore(r.backend);
  r.port = FakeUnifiedPush(installed: installed, defaultPackage: defaultPackage)
    ..autoEndpoint = _endpoint;
  r.clock = FakeClock(DateTime.utc(2026, 12, 13, 12));
  r.engine.serverInfoResult = info;
  r.service = PushService(
    engine: r.engine,
    settings: r.settings,
    secrets: r.secrets,
    platform: FakePlatformInfo(
      labels: {'io.ntfy': 'ntfy', 'org.other': 'Other'},
    ),
    port: r.port,
    clock: r.clock,
  );
  return r;
}

/// Lets the callbacks the fake delivers (unawaited) finish.
Future<void> _settle() => Future<void>.delayed(Duration.zero);

void main() {
  test('uses the default distributor and registers with the server', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    await r.service.start();
    await _settle();

    expect(r.service.state, InstantSyncState.on);
    expect(r.service.distributorLabel, 'ntfy');
    expect(r.port.lastVapid, 'vapid-key');
    expect(r.registers, hasLength(1));
    expect(r.registers.single.server, _server);
    expect(r.registers.single.args, {
      'token': 'tok',
      'endpoint': 'https://push.example.com/abc',
      'p256dh': 'pub-key_',
      'auth': 'auth-key_',
    });
    final stored = await r.secrets.push.read();
    expect(stored?.endpoint, 'https://push.example.com/abc');
    expect(r.settings.lastPushRegister, r.clock.now().millisecondsSinceEpoch);
  });

  test('one installed distributor is saved without asking', () async {
    final r = await _rig(installed: ['io.ntfy']);
    await r.service.start();
    await _settle();

    expect(r.port.calls, contains('saveDistributor:io.ntfy'));
    expect(r.service.state, InstantSyncState.on);
    expect(r.service.distributorLabel, 'ntfy');
  });

  test('several and no default → choose; choosing registers', () async {
    final r = await _rig(installed: ['io.ntfy', 'org.other']);
    await r.service.start();
    await _settle();
    expect(r.service.state, InstantSyncState.choose);
    expect(r.registers, isEmpty);
    expect(await r.service.distributors(), [
      (package: 'io.ntfy', label: 'ntfy'),
      (package: 'org.other', label: 'Other'),
    ]);

    await r.service.choose('org.other');
    await _settle();
    expect(r.service.state, InstantSyncState.on);
    expect(r.service.distributorLabel, 'Other');
    expect(r.registers, hasLength(1));
  });

  test('none → noDistributor and no server call', () async {
    final r = await _rig();
    await r.service.start();
    await _settle();
    expect(r.service.state, InstantSyncState.noDistributor);
    expect(r.registers, isEmpty);
    expect(r.port.calls, isNot(contains('register')));
  });

  test(
    'a 400 from register → unavailable, sync untouched, no retry loop',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      r.engine.fail(
        'pushRegister',
        const VelvetException('invalid_input', 'bad keys'),
      );
      var notified = 0;
      r.service.addListener(() => notified++);
      await r.service.start();
      await _settle();

      expect(r.service.state, InstantSyncState.unavailable);
      expect(notified, greaterThan(0));
      // The failure notified listeners, none of which tried again.
      await _settle();
      expect(r.registers, hasLength(1));
      expect(r.engine.callsTo('syncSession'), isEmpty);
      expect(r.settings.lastPushRegister, isNull);
    },
  );

  test(
    'server without push → hidden, and a leftover registration goes',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      await r.service.start();
      await _settle();
      expect(await r.secrets.push.read(), isNotNull);
      r.engine.serverInfoResult = const ServerInfoDto(
        signup: 'open',
        smtp: false,
        emailConfirmation: false,
        version: 'fake',
        push: false,
      );
      await r.service.start();
      expect(r.service.state, InstantSyncState.hidden);
      expect(r.port.calls, contains('unregister'));
      expect(await r.secrets.push.read(), isNull);
      expect(r.unregisters, isEmpty);
    },
  );

  test('server without push → hidden', () async {
    final r = await _rig(
      installed: ['io.ntfy'],
      info: const ServerInfoDto(
        signup: 'open',
        smtp: false,
        emailConfirmation: false,
        version: 'fake',
        push: false,
      ),
    );
    await r.service.start();
    expect(r.service.state, InstantSyncState.hidden);
    expect(r.port.calls, ['initialize']);
    expect(r.registers, isEmpty);
  });

  test(
    'the plugin listens before the server is asked (offline start)',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      r.engine.fail('accountInfo', Exception('offline'));
      await r.service.start();
      expect(r.service.state, InstantSyncState.unavailable);
      expect(r.port.calls, ['initialize']);
      expect(r.registers, isEmpty);
    },
  );

  test('resume retries a start that ended unavailable, once', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    r.engine.fail('accountInfo', Exception('offline'));
    await r.service.start();
    expect(r.service.state, InstantSyncState.unavailable);
    await r.service.retryIfUnavailable();
    await _settle();
    expect(r.service.state, InstantSyncState.on);
    expect(r.port.calls.where((c) => c == 'initialize'), hasLength(1));
    expect(r.registers, hasLength(1));
    // Now on: a resume does nothing.
    await r.service.retryIfUnavailable();
    expect(r.registers, hasLength(1));
  });

  test('local-only → hidden and nothing registered', () async {
    final r = await _rig(installed: ['io.ntfy'], synced: false);
    await r.service.start();
    expect(r.service.state, InstantSyncState.hidden);
    expect(r.port.calls, isEmpty);
    expect(r.engine.accountCalls, isEmpty);
  });

  test('signed out → hidden', () async {
    final r = await _rig(installed: ['io.ntfy'], signedIn: false);
    await r.service.start();
    expect(r.service.state, InstantSyncState.hidden);
    expect(r.registers, isEmpty);
  });

  test(
    'setEnabled(false) unregisters both and stays off across start()',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      await r.service.start();
      await _settle();
      expect(r.service.state, InstantSyncState.on);

      await r.service.setEnabled(false);
      expect(r.service.state, InstantSyncState.off);
      expect(r.unregisters, hasLength(1));
      expect(r.port.calls, contains('unregister'));
      expect(await r.secrets.push.read(), isNull);
      expect(r.settings.instantSync, isFalse);

      await r.service.start();
      await _settle();
      expect(r.service.state, InstantSyncState.off);
      expect(r.registers, hasLength(1));

      await r.service.setEnabled(true);
      await _settle();
      expect(r.service.state, InstantSyncState.on);
      expect(r.registers, hasLength(2));
    },
  );

  test('disable unregisters at the server only when asked', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    await r.service.start();
    await _settle();
    await r.service.disable(unregisterServer: false);
    expect(r.unregisters, isEmpty);
    expect(r.port.calls, contains('unregister'));
    expect(await r.secrets.push.read(), isNull);
    expect(r.service.state, InstantSyncState.hidden);
  });

  test(
    'unregistered and failed callbacks → unavailable, or noDistributor',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      await r.service.start();
      await _settle();

      r.port.deliverFailure();
      await _settle();
      expect(r.service.state, InstantSyncState.unavailable);

      r.port.installed = [];
      r.port.deliverUnregistered();
      await _settle();
      expect(r.service.state, InstantSyncState.noDistributor);
      expect(r.registers, hasLength(1));
    },
  );

  test('a temporary endpoint is not registered', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    r.port.autoEndpoint = const PushEndpointData(
      'https://push.example.com/tmp',
      pubKey: 'k',
      auth: 'a',
      temporary: true,
    );
    await r.service.start();
    await _settle();
    expect(r.registers, isEmpty);
  });

  test('refreshIfDue re-registers after 24 h only', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    await r.service.start();
    await _settle();
    expect(r.registers, hasLength(1));

    r.clock.set(r.clock.now().add(const Duration(hours: 23)));
    await r.service.refreshIfDue();
    expect(r.registers, hasLength(1));

    r.clock.set(r.clock.now().add(const Duration(hours: 2)));
    await r.service.refreshIfDue();
    expect(r.registers, hasLength(2));
    expect(r.registers.last.args['endpoint'], 'https://push.example.com/abc');
    expect(r.settings.lastPushRegister, r.clock.now().millisecondsSinceEpoch);

    await r.service.refreshIfDue();
    expect(r.registers, hasLength(2));
  });

  test('two concurrent starts register once', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    await Future.wait([r.service.start(), r.service.start()]);
    await _settle();
    expect(r.registers, hasLength(1));
    expect(r.port.calls.where((c) => c == 'register'), hasLength(1));
    expect(r.port.calls.where((c) => c == 'initialize'), hasLength(1));
  });

  test('start during choose registers once', () async {
    final r = await _rig(installed: ['io.ntfy', 'org.other']);
    await r.service.start();
    await _settle();
    expect(r.service.state, InstantSyncState.choose);
    await Future.wait([r.service.choose('org.other'), r.service.start()]);
    await _settle();
    expect(r.registers, hasLength(1));
    expect(r.port.calls.where((c) => c == 'register'), hasLength(1));
  });

  test('two chooses run in order, one register each', () async {
    final r = await _rig(installed: ['io.ntfy', 'org.other']);
    await r.service.start();
    await Future.wait([
      r.service.choose('io.ntfy'),
      r.service.choose('org.other'),
    ]);
    await _settle();
    final saves = r.port.calls.where((c) => c.startsWith('saveDistributor'));
    expect(saves, ['saveDistributor:io.ntfy', 'saveDistributor:org.other']);
    expect(r.port.calls.where((c) => c == 'register'), hasLength(2));
    expect(r.registers, hasLength(2));
  });

  test('a failed early initialize is tried again within the start', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    r.port.failInitializeOnce = true;
    await r.service.start();
    await _settle();
    expect(r.port.calls.where((c) => c == 'initialize'), hasLength(2));
    expect(r.service.state, InstantSyncState.on);
    expect(r.registers, hasLength(1));
  });

  test('a start whose initialize failed is retried by a later start', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    // Both the early attempt and the one in the registration fail.
    r.port.failInitializeTimes = 2;
    await r.service.start();
    expect(r.service.state, InstantSyncState.unavailable);
    expect(r.registers, isEmpty);
    await r.service.start();
    await _settle();
    expect(r.service.state, InstantSyncState.on);
    expect(r.registers, hasLength(1));
  });

  test('an endpoint after disable is ignored', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    r.port.autoEndpoint = null;
    await r.service.start();
    await r.service.disable(unregisterServer: true);
    r.port.deliverEndpoint(_endpoint);
    await _settle();
    expect(await r.secrets.push.read(), isNull);
    expect(r.registers, isEmpty);
    expect(r.service.state, InstantSyncState.hidden);
  });

  test(
    'unregistered and failed callbacks after disable change nothing',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      await r.service.start();
      await _settle();
      await r.service.setEnabled(false);
      expect(r.service.state, InstantSyncState.off);
      r.port.deliverUnregistered();
      r.port.deliverFailure();
      await _settle();
      expect(r.service.state, InstantSyncState.off);
    },
  );

  test('keys are converted to base64url without padding', () {
    expect(base64UrlNoPad('ab+/cd=='), 'ab-_cd');
    expect(base64UrlNoPad('ab-_cd'), 'ab-_cd');
  });

  test(
    'a standard base64 key from the distributor is sent as base64url',
    () async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      r.port.autoEndpoint = const PushEndpointData(
        'https://push.example.com/abc',
        pubKey: 'a+b/c==',
        auth: 'x+y/z=',
      );
      await r.service.start();
      await _settle();
      expect(r.registers.single.args['p256dh'], 'a-b_c');
      expect(r.registers.single.args['auth'], 'x-y_z');
    },
  );

  test('clearAll deletes the push secret', () async {
    final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
    await r.service.start();
    await _settle();
    expect(await r.secrets.push.read(), isNotNull);
    await r.secrets.clearAll();
    expect(await r.secrets.push.read(), isNull);
  });

  group('account ops', () {
    Future<(_Rig, AccountService)> registered() async {
      final r = await _rig(installed: ['io.ntfy'], defaultPackage: 'io.ntfy');
      await r.service.start();
      await _settle();
      expect(await r.secrets.push.read(), isNotNull);
      final service = AccountService(
        engine: r.engine,
        settings: r.settings,
        secrets: r.secrets,
        sync: SyncController(r.engine, r.settings, r.secrets, r.clock),
        signIn: SignIn(
          engine: r.engine,
          settings: r.settings,
          secrets: r.secrets,
          deviceName: () async => 'Velvet on test',
        ),
        clock: r.clock,
        push: r.service,
      );
      return (r, service);
    }

    test('sign out unregisters and clears the push secret', () async {
      final (r, accounts) = await registered();
      await accounts.signOut(removeData: false);
      expect(r.unregisters.single.args['token'], 'tok');
      expect(r.port.calls, contains('unregister'));
      expect(await r.secrets.push.read(), isNull);
      expect(r.service.state, InstantSyncState.hidden);
    });

    test('sign out and remove data unregisters and clears it', () async {
      final (r, accounts) = await registered();
      await accounts.signOut(removeData: true);
      expect(r.unregisters, hasLength(1));
      expect(r.backend.values, isEmpty);
      expect(r.service.state, InstantSyncState.hidden);
    });

    test('a failed server unregister does not stop the sign out', () async {
      final (r, accounts) = await registered();
      r.engine.fail(
        'pushUnregister',
        const VelvetException('sync_unreachable', 'x'),
      );
      await accounts.signOut(removeData: false);
      expect(r.backend.values.containsKey('session'), isFalse);
      expect(await r.secrets.push.read(), isNull);
    });

    test('a session found revoked clears the push registration', () async {
      final (r, _) = await registered();
      await r.secrets.session.delete();
      await r.service.start();
      await _settle();
      expect(r.unregisters, isEmpty);
      expect(await r.secrets.push.read(), isNull);
      expect(r.port.calls, contains('unregister'));
      expect(r.service.state, InstantSyncState.hidden);
    });

    test('the sync reading signed out clears the push registration', () async {
      final (r, accounts) = await registered();
      await r.secrets.session.delete();
      await accounts.sync.syncNow();
      await _settle();
      expect(r.unregisters, isEmpty);
      expect(await r.secrets.push.read(), isNull);
      expect(r.service.state, InstantSyncState.hidden);
    });

    test('a signed-out status while a session exists keeps the push', () async {
      final (r, accounts) = await registered();
      await accounts.sync.syncNow();
      await _settle();
      // Signed out is only the status: the session is stored.
      accounts.sync.status = SyncStatus.signedOut;
      await _settle();
      expect(await r.secrets.push.read(), isNotNull);
      expect(r.service.state, InstantSyncState.on);
    });

    test('use on this device only stops the pushes', () async {
      final (r, accounts) = await registered();
      await r.secrets.session.delete();
      await accounts.chooseLocalOnly();
      expect(r.unregisters, isEmpty);
      expect(r.port.calls, contains('unregister'));
      expect(await r.secrets.push.read(), isNull);
    });
  });
}
