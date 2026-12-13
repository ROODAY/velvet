import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/state/secret_store.dart';
import 'package:prio/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';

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

    test('stale prioKey reads as welcome', () async {
      // A 0.3.x device: its `prio1:` key in secure storage and the old
      // flags in the preferences, no account. Nothing reads any of them.
      final s = await load({
        'mode': 'synced',
        'hasLegacyKey': true,
        'legacyKeyChecked': true,
      });
      final backend = MemorySecretBackend({'prioKey': 'prio1:k'});
      SecretStore(backend);
      expect(s.mode, DeviceMode.welcome);
      expect(backend.values, {'prioKey': 'prio1:k'});
      expect(backend.log, isEmpty);
    });

    test('otherwise local is local', () async {
      expect((await load({'mode': 'local'})).mode, DeviceMode.local);
    });

    test('otherwise welcome', () async {
      expect((await load()).mode, DeviceMode.welcome);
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

  group('secret store', () {
    test('clearAll removes a stale prioKey', () async {
      // Nothing reads a 0.3.x `prio1:` key: removing this device's data
      // deletes it by name with every other secret.
      final backend = MemorySecretBackend({
        'session': 's',
        'encryptionKey': 'k',
        'pendingKey': '{}',
        'prioKey': 'prio1:k',
        'unrelated': 'x',
      });
      await SecretStore(backend).clearAll();
      expect(backend.values, {'unrelated': 'x'});
      expect(backend.log, contains('delete:prioKey'));
    });
  });
}
