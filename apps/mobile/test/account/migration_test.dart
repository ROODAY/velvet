// The 0.3.x migration: a device that synced with a bare `prio1:` key (no
// account) signs in with its password only. The key's client id names the
// account, so the key unlocks it with no key entry; the device keeps its
// tasks and never syncs on the bare key again.

import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/account/session_sync.dart';
import 'package:prio/src/account/signin.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/secret_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';

const server = 'https://tasks.example.com/sync';
const id = '11111111-1111-4111-8111-111111111111';
const other = '33333333-3333-4333-8333-333333333333';
final raw = 'r' * 43;

/// A `prio1:` key as the fake reads it: `prio1:<client id>:<raw secret>`.
String legacyKey(String clientId) => 'prio1:$clientId:$raw';

/// A fake core with this device's tasks: a clear or a keep-remote join
/// drops them, as the core's would.
class MigrationEngine extends FakeEngineApi {
  /// This device's tasks, by title.
  final Set<String> local = {'from 0.3.x'};

  MigrationEngine() {
    signedInResult = SignedInDto(token: 't' * 43, clientId: id, keyFormat: 1);
  }

  @override
  ParsedKeyDto parseKey(String text) {
    super.parseKey(text);
    final parts = text.trim().split(':');
    return ParsedKeyDto(key: parts[2], legacyClientId: parts[1]);
  }

  @override
  String? legacyKeyServer(String key) {
    super.legacyKeyServer(key);
    return server;
  }

  @override
  Future<SyncResultDto> joinSession(
    SessionConfigDto cfg,
    String? lastClientId,
    JoinModeDto? mode,
  ) {
    if (mode == JoinModeDto.keepRemote) local.clear();
    return super.joinSession(cfg, lastClientId, mode);
  }

  @override
  Future<void> clear() {
    local.clear();
    return super.clear();
  }
}

class Device {
  final MigrationEngine engine;
  final AppSettings settings;
  final MemorySecretBackend backend;
  final SecretStore secrets;
  final SignIn signIn;

  Device(this.engine, this.settings, this.backend, this.secrets)
    : signIn = SignIn(
        engine: engine,
        settings: settings,
        secrets: secrets,
        deviceName: () async => 'Prio on Pixel 8',
      );
}

/// A 0.3.x device: its `prio1:` key under `prioKey`, its client id as
/// `lastClientId`, its server as `serverUrl`, one local task.
Future<Device> device03({required String keyOf}) async {
  SharedPreferences.setMockInitialValues({
    'lastClientId': keyOf,
    'serverUrl': server,
    'mode': 'synced',
  });
  final settings = await AppSettings.load();
  final backend = MemorySecretBackend.legacy(legacyKey(keyOf));
  final secrets = SecretStore(settings, backend);
  await secrets.legacyKey.refreshFlag();
  return Device(MigrationEngine(), settings, backend, secrets);
}

void main() {
  test('a 0.3.x device signs in without its key and keeps its tasks', () async {
    final d = await device03(keyOf: id);
    expect(d.settings.mode, DeviceMode.synced);

    // Bare-key sync is gone: the device reads signed out and asks nothing.
    final a = await syncAttempt(
      SessionDeps(engine: d.engine, settings: d.settings, secrets: d.secrets),
    );
    expect(a.status, SyncStatus.signedOut);
    expect(d.engine.calls, isEmpty);

    expect(
      await d.signIn.login(server, 'a@example.test', 'pw'),
      const DoneStep(0),
    );
    final joins = d.engine.callsTo('joinSession');
    expect(joins, hasLength(1));
    expect(joins.single.args['mode'], isNull);
    expect(joins.single.args['lastClientId'], id);
    expect((joins.single.args['cfg']! as SessionConfigDto).key, raw);
    expect(d.engine.calls, isNot(contains('clear')));

    expect(d.backend.legacyKey, isNull);
    expect(d.settings.hasLegacyKey, isFalse);
    expect(d.backend.values['encryptionKey'], raw);
    expect(d.settings.account?.clientId, id);
    expect(d.settings.mode, DeviceMode.synced);
    expect(d.engine.local, {'from 0.3.x'});
  });

  test('a 0.3.x key of another account asks for the key', () async {
    final d = await device03(keyOf: other);
    expect(
      await d.signIn.login(server, 'a@example.test', 'pw'),
      const KeyStep(false),
    );
    expect(d.engine.callsTo('joinSession'), isEmpty);
    expect(d.backend.values['encryptionKey'], isNull);
    expect(d.engine.local, {'from 0.3.x'});
  });
}
