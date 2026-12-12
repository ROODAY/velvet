import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/state/secret_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'package:prio/src/rust/api/types.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';

Future<AppSettings> load([Map<String, Object> initial = const {}]) async {
  SharedPreferences.setMockInitialValues(initial);
  return AppSettings.load();
}

void main() {
  test('defaults', () async {
    final s = await load();
    expect(s.mode, DeviceMode.welcome);
    expect(s.reminderMinutes, 540);
    expect(s.theme, ThemeChoice.system);
    expect(s.lastClientId, isNull);
    expect(s.shownReminders, isEmpty);
    expect(s.askedExactAlarm, isFalse);
    expect(s.askedBatteryOpt, isFalse);
    expect(s.askedNotifications, isFalse);
    expect(s.serverUrl, isNull);
    expect(s.lastMoveCheck, isNull);
    expect(s.movedNotice, isNull);
  });

  test('server setting round-trips through a reload', () async {
    final s = await load();
    s.serverUrl = 'https://tasks.example.com/sync';
    s.lastMoveCheck = 1234;
    s.movedNotice = 'new.example.com';
    await Future<void>.delayed(Duration.zero);
    final again = await AppSettings.load();
    expect(again.serverUrl, 'https://tasks.example.com/sync');
    expect(again.lastMoveCheck, 1234);
    expect(again.movedNotice, 'new.example.com');
    again.lastMoveCheck = null;
    again.movedNotice = null;
    expect(again.lastMoveCheck, isNull);
    expect(again.movedNotice, isNull);
  });

  test('values round-trip through a reload', () async {
    final s = await load();
    s.mode = DeviceMode.local;
    s.theme = ThemeChoice.dark;
    s.lastClientId = 'abc';
    s.askedExactAlarm = true;
    s.askedBatteryOpt = true;
    s.askedNotifications = true;
    s.reminderMinutes = 8 * 60 + 30;
    await Future<void>.delayed(Duration.zero);
    final again = await AppSettings.load();
    expect(again.mode, DeviceMode.local);
    expect(again.theme, ThemeChoice.dark);
    expect(again.lastClientId, 'abc');
    expect(
      again.askedExactAlarm &&
          again.askedBatteryOpt &&
          again.askedNotifications,
      isTrue,
    );
    expect(again.reminderMinutes, 510);
  });

  test('reminderMinutes off is stored as -1 and reads back as null', () async {
    final s = await load();
    s.reminderMinutes = null;
    await Future<void>.delayed(Duration.zero);
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getInt('reminderMinutes'), -1);
    expect((await AppSettings.load()).reminderMinutes, isNull);
  });

  test('shownReminders round-trips as JSON', () async {
    final s = await load();
    await s.saveShown({'t1@5': 1000, 't2@9': 2000});
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getString('shownReminders'), isA<String>());
    expect((await AppSettings.load()).shownReminders, {
      't1@5': 1000,
      't2@9': 2000,
    });
  });

  test('notifies listeners on change', () async {
    final s = await load();
    var n = 0;
    s.addListener(() => n++);
    s.theme = ThemeChoice.light;
    expect(n, 1);
  });

  group('device mode', () {
    const record = AccountRecord(
      email: 'a@example.test',
      clientId: 'uuid-1',
      keyFormat: 2,
    );

    test('an account is synced', () async {
      final s = await load({'mode': 'local'});
      s.account = record;
      expect(s.mode, DeviceMode.synced);
    });

    test('a legacy key is synced', () async {
      final s = await load({'mode': 'local'});
      final secrets = SecretStore(s, MemorySecretBackend());
      await secrets.legacyKey.write('prio1:k');
      expect(s.hasLegacyKey, isTrue);
      expect(s.mode, DeviceMode.synced);
      await secrets.legacyKey.delete();
      expect(s.hasLegacyKey, isFalse);
      expect(s.mode, DeviceMode.local);
    });

    test('the flag is filled from secure storage', () async {
      final s = await load();
      await SecretStore(
        s,
        MemorySecretBackend.legacy('prio1:k'),
      ).legacyKey.refreshFlag();
      expect(s.mode, DeviceMode.synced);
      await SecretStore(s, MemorySecretBackend()).legacyKey.refreshFlag();
      expect(s.mode, DeviceMode.welcome);
    });

    test('otherwise local is local', () async {
      expect((await load({'mode': 'local'})).mode, DeviceMode.local);
    });

    test('otherwise welcome', () async {
      expect((await load()).mode, DeviceMode.welcome);
    });

    test('a stored synced stays synced until secure storage is read', () async {
      // A 0.3.x device upgraded: its secure storage didn't answer at start.
      final s = await load({'mode': 'synced'});
      expect(s.mode, DeviceMode.synced);
      await expectLater(
        SecretStore(s, ThrowingSecretBackend()).legacyKey.refreshFlag(),
        throwsException,
      );
      expect(s.legacyKeyChecked, isFalse);
      expect(s.mode, DeviceMode.synced);
      // Read with its key: synced through the flag from then on.
      await SecretStore(
        s,
        MemorySecretBackend.legacy('prio1:k'),
      ).legacyKey.refreshFlag();
      expect(s.legacyKeyChecked, isTrue);
      expect(s.mode, DeviceMode.synced);
      // Read without a key (it was turned off elsewhere): welcome.
      final t = await load({'mode': 'synced'});
      await SecretStore(t, MemorySecretBackend()).legacyKey.refreshFlag();
      expect(t.mode, DeviceMode.welcome);
    });

    test('the account record round-trips as JSON', () async {
      final s = await load();
      expect(s.account, isNull);
      s.account = record;
      await Future<void>.delayed(Duration.zero);
      final prefs = await SharedPreferences.getInstance();
      expect(prefs.getString('account'), isA<String>());
      expect(
        prefs.getString('account'),
        '{"email":"a@example.test","clientId":"uuid-1","keyFormat":2}',
      );
      expect((await AppSettings.load()).account, record);
      s.account = null;
      expect(s.account, isNull);
      expect((await AppSettings.load()).account, isNull);
    });

    test('an unreadable account record reads as none', () async {
      expect((await load({'account': 'not json'})).account, isNull);
    });
  });

  group('backfillLastClientId', () {
    test(
      'a stored key with no lastClientId gets it from keyClientId',
      () async {
        final s = await load();
        final engine = FakeEngineApi()..keyClientIdResult = (_) => 'uuid-1';
        await backfillLastClientId(
          s,
          SecretStore(s, MemorySecretBackend.legacy('prio1:k')),
          engine.keyClientId,
        );
        expect(s.lastClientId, 'uuid-1');
      },
    );

    test('keeps an existing lastClientId and does not read the key', () async {
      final s = await load({'lastClientId': 'old'});
      final engine = FakeEngineApi();
      await backfillLastClientId(
        s,
        SecretStore(s, MemorySecretBackend.legacy('prio1:k')),
        engine.keyClientId,
      );
      expect(s.lastClientId, 'old');
      expect(engine.calls, isEmpty);
    });

    test('no stored key leaves it unset', () async {
      final s = await load();
      await backfillLastClientId(
        s,
        SecretStore(s, MemorySecretBackend()),
        FakeEngineApi().keyClientId,
      );
      expect(s.lastClientId, isNull);
    });
  });

  group('backfillServerUrl', () {
    test("a stored key with no server gets the key's URL, offline", () async {
      final s = await load();
      final engine = FakeEngineApi()
        ..keyInfoResult = const KeyInfoDto(
          url: '  https://tasks.example.com/sync/ ',
        );
      await backfillServerUrl(
        s,
        SecretStore(s, MemorySecretBackend.legacy('prio1:k')),
        engine,
      );
      expect(s.serverUrl, 'https://tasks.example.com/sync');
      // Nothing touched the network.
      expect(engine.calls, ['checkKey', 'normalizeServer']);
    });

    test('a set server wins and the key is not read', () async {
      final s = await load({'serverUrl': 'https://new.example.com/sync'});
      final engine = FakeEngineApi();
      await backfillServerUrl(
        s,
        SecretStore(s, ThrowingSecretBackend()),
        engine,
      );
      expect(s.serverUrl, 'https://new.example.com/sync');
      expect(engine.calls, isEmpty);
    });

    test('no key, or a key whose URL is unusable, leaves it unset', () async {
      final s = await load();
      final engine = FakeEngineApi();
      await backfillServerUrl(s, SecretStore(s, MemorySecretBackend()), engine);
      expect(s.serverUrl, isNull);
      engine.keyInfoResult = const KeyInfoDto(url: 'not a url');
      await backfillServerUrl(
        s,
        SecretStore(s, MemorySecretBackend.legacy('prio1:k')),
        engine,
      );
      expect(s.serverUrl, isNull);
    });
  });
}
