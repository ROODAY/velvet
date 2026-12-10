import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/state/key_store.dart';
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
    s.mode = DeviceMode.synced;
    s.theme = ThemeChoice.dark;
    s.lastClientId = 'abc';
    s.askedExactAlarm = true;
    s.askedBatteryOpt = true;
    s.askedNotifications = true;
    s.reminderMinutes = 8 * 60 + 30;
    await Future<void>.delayed(Duration.zero);
    final again = await AppSettings.load();
    expect(again.mode, DeviceMode.synced);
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

  group('backfillLastClientId', () {
    test(
      'a stored key with no lastClientId gets it from keyClientId',
      () async {
        final s = await load();
        final engine = FakeEngineApi()..keyClientIdResult = (_) => 'uuid-1';
        await backfillLastClientId(
          s,
          KeyStore(MemoryKeyBackend('prio1:k')),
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
        KeyStore(MemoryKeyBackend('prio1:k')),
        engine.keyClientId,
      );
      expect(s.lastClientId, 'old');
      expect(engine.calls, isEmpty);
    });

    test('no stored key leaves it unset', () async {
      final s = await load();
      await backfillLastClientId(
        s,
        KeyStore(MemoryKeyBackend()),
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
      await backfillServerUrl(s, KeyStore(MemoryKeyBackend('prio1:k')), engine);
      expect(s.serverUrl, 'https://tasks.example.com/sync');
      // Nothing touched the network.
      expect(engine.calls, ['checkKey', 'normalizeServer']);
    });

    test('a set server wins and the key is not read', () async {
      final s = await load({'serverUrl': 'https://new.example.com/sync'});
      final engine = FakeEngineApi();
      await backfillServerUrl(s, KeyStore(ThrowingKeyBackend()), engine);
      expect(s.serverUrl, 'https://new.example.com/sync');
      expect(engine.calls, isEmpty);
    });

    test('no key, or a key whose URL is unusable, leaves it unset', () async {
      final s = await load();
      final engine = FakeEngineApi();
      await backfillServerUrl(s, KeyStore(MemoryKeyBackend()), engine);
      expect(s.serverUrl, isNull);
      engine.keyInfoResult = const KeyInfoDto(url: 'not a url');
      await backfillServerUrl(s, KeyStore(MemoryKeyBackend('prio1:k')), engine);
      expect(s.serverUrl, isNull);
    });
  });
}
