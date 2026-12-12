import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../core/engine.dart';
import 'secret_store.dart';

enum DeviceMode { welcome, local, synced }

enum ThemeChoice { system, light, dark }

const defaultReminderMinutes = 540;

/// The account this device signs in to: no secret, only who and which key
/// format. Stored as JSON `{email, clientId, keyFormat}` under `account`.
@immutable
class AccountRecord {
  final String email;
  final String clientId;

  /// 1 (Taskwarrior's raw secret) or 2 (the derived one).
  final int keyFormat;

  const AccountRecord({
    required this.email,
    required this.clientId,
    required this.keyFormat,
  });

  AccountRecord copyWith({String? clientId, int? keyFormat}) => AccountRecord(
    email: email,
    clientId: clientId ?? this.clientId,
    keyFormat: keyFormat ?? this.keyFormat,
  );

  String encode() => jsonEncode({
    'email': email,
    'clientId': clientId,
    'keyFormat': keyFormat,
  });

  /// Null when [raw] isn't an account record.
  static AccountRecord? decode(String raw) {
    try {
      final m = jsonDecode(raw) as Map<String, dynamic>;
      return AccountRecord(
        email: m['email'] as String,
        clientId: m['clientId'] as String,
        keyFormat: (m['keyFormat'] as num).toInt() == 1 ? 1 : 2,
      );
    } on Object {
      return null;
    }
  }

  @override
  bool operator ==(Object other) =>
      other is AccountRecord &&
      other.email == email &&
      other.clientId == clientId &&
      other.keyFormat == keyFormat;

  @override
  int get hashCode => Object.hash(email, clientId, keyFormat);

  @override
  String toString() => 'AccountRecord($clientId, format $keyFormat)';
}

/// Device-local settings. Setters update memory at once and write behind.
class AppSettings extends ChangeNotifier {
  final SharedPreferences _prefs;

  AppSettings._(this._prefs);

  static Future<AppSettings> load() async =>
      AppSettings._(await SharedPreferences.getInstance());

  Map<String, Object?> _snapshot() => {
    for (final k in _prefs.getKeys()) k: _prefs.get(k),
  };

  /// Re-reads what another isolate (a background run) wrote. Listeners are
  /// told only if a value changed.
  Future<void> reload() async {
    final before = _snapshot();
    await _prefs.reload();
    if (!mapEquals(before, _snapshot())) notifyListeners();
  }

  void _put(String key, Object? value) {
    if (value is String) {
      _prefs.setString(key, value);
    } else if (value is int) {
      _prefs.setInt(key, value);
    } else if (value is bool) {
      _prefs.setBool(key, value);
    } else {
      _prefs.remove(key);
    }
    notifyListeners();
  }

  T _enum<T extends Enum>(List<T> values, String key, T fallback) {
    final s = _prefs.getString(key);
    return values.firstWhere((v) => v.name == s, orElse: () => fallback);
  }

  /// The device mode, as the web's `deviceModeOf`: an [account] or a legacy
  /// `prio1:` key ([hasLegacyKey]) means synced; otherwise a stored `local`
  /// means local; otherwise nothing is chosen yet (welcome). Setting it
  /// stores the choice, which only counts with no account and no legacy key.
  ///
  /// Until secure storage has been read once ([legacyKeyChecked]), a stored
  /// `synced` still means synced, as before the upgrade: a 0.3.x device whose
  /// secure storage was slow at its first start is never shown Welcome.
  DeviceMode get mode {
    if (account != null || hasLegacyKey) return DeviceMode.synced;
    final stored = _prefs.getString('mode');
    if (!legacyKeyChecked && stored == DeviceMode.synced.name) {
      return DeviceMode.synced;
    }
    return stored == DeviceMode.local.name
        ? DeviceMode.local
        : DeviceMode.welcome;
  }

  set mode(DeviceMode v) => _put('mode', v.name);

  /// The account this device signs in to, or null. Its secrets (the session,
  /// the key) are in `SecretStore`, never here.
  AccountRecord? get account {
    final raw = _prefs.getString('account');
    return raw == null ? null : AccountRecord.decode(raw);
  }

  set account(AccountRecord? v) => _put('account', v?.encode());

  /// Whether secure storage holds a legacy `prio1:` key. Kept by
  /// `SecretStore`'s writes and deletes of it, and filled once at startup
  /// (secure storage can't be read synchronously).
  bool get hasLegacyKey => _prefs.getBool('hasLegacyKey') ?? false;
  set hasLegacyKey(bool v) => _put('hasLegacyKey', v ? true : null);

  /// Whether [hasLegacyKey] has been filled from secure storage at least
  /// once (`LegacyKeySecret.refreshFlag` succeeded).
  bool get legacyKeyChecked => _prefs.getBool('legacyKeyChecked') ?? false;
  set legacyKeyChecked(bool v) => _put('legacyKeyChecked', v ? true : null);

  String? get lastClientId => _prefs.getString('lastClientId');
  set lastClientId(String? v) => _put('lastClientId', v);

  /// The sync server this device syncs with (normalized), stored next to the
  /// key. The key's own URL only fills it in.
  String? get serverUrl => _prefs.getString('serverUrl');
  set serverUrl(String? v) => _put('serverUrl', v);

  /// When the server was last asked whether it moved (ms since epoch).
  int? get lastMoveCheck => _prefs.getInt('lastMoveCheck');
  set lastMoveCheck(int? v) => _put('lastMoveCheck', v);

  /// An upload to [serverUrl] was started and has not finished. The core's
  /// upload rebuilds this replica before it sends anything, so a rebuilt
  /// replica must only ever go to that server, by retrying the upload; a
  /// plain sync anywhere would put its whole state over others' changes.
  bool get pendingUpload => _prefs.getBool('pendingUpload') ?? false;
  set pendingUpload(bool v) => _put('pendingUpload', v ? true : null);

  /// The host the server moved to, until the notice has been shown once.
  String? get movedNotice => _prefs.getString('movedNotice');
  set movedNotice(String? v) => _put('movedNotice', v);

  /// Minutes after midnight for all-day reminders; null means off.
  int? get reminderMinutes {
    final v = _prefs.getInt('reminderMinutes');
    if (v == null) return defaultReminderMinutes;
    return v < 0 ? null : v;
  }

  set reminderMinutes(int? v) => _put('reminderMinutes', v ?? -1);

  ThemeChoice get theme =>
      _enum(ThemeChoice.values, 'theme', ThemeChoice.system);
  set theme(ThemeChoice v) => _put('theme', v.name);

  Map<String, int> get shownReminders {
    final raw = _prefs.getString('shownReminders');
    if (raw == null) return {};
    try {
      return (jsonDecode(raw) as Map<String, dynamic>).map(
        (k, v) => MapEntry(k, (v as num).toInt()),
      );
    } on Object {
      return {};
    }
  }

  /// Records [shown]. Another isolate (the app, a background run) may have
  /// recorded reminders since this one loaded, so what is on disk now is
  /// merged in first, keeping the later time per key. [prune] then drops
  /// what is too old to matter.
  Future<void> saveShown(
    Map<String, int> shown, {
    Map<String, int> Function(Map<String, int>)? prune,
  }) async {
    await reload();
    var merged = Map<String, int>.of(shownReminders);
    shown.forEach((k, v) {
      final old = merged[k];
      if (old == null || v > old) merged[k] = v;
    });
    if (prune != null) merged = Map<String, int>.of(prune(merged));
    await _prefs.setString('shownReminders', jsonEncode(merged));
    notifyListeners();
  }

  /// Timers armed with the OS: reminder key to fire time (ms). The OS shows
  /// them without Dart, so at the next replan those past due count as shown.
  Map<String, int> get armedReminders {
    final raw = _prefs.getString('armedReminders');
    if (raw == null) return {};
    try {
      return (jsonDecode(raw) as Map<String, dynamic>).map(
        (k, v) => MapEntry(k, (v as num).toInt()),
      );
    } on Object {
      return {};
    }
  }

  Future<void> saveArmed(Map<String, int> armed) async {
    await _prefs.setString('armedReminders', jsonEncode(armed));
  }

  /// When the background sync task last ran (ms since epoch), if ever.
  int? get lastBackgroundRun => _prefs.getInt('lastBackgroundRun');
  set lastBackgroundRun(int? v) => _put('lastBackgroundRun', v);

  /// Actions a background run could not do (the engine did not open in
  /// time), such as `complete:<task id>`; replayed at the next start.
  List<String> get pendingActions =>
      _prefs.getStringList('pendingActions') ?? const [];

  Future<void> addPendingAction(String action) async {
    await reload();
    final now = pendingActions;
    if (now.contains(action)) return;
    await _prefs.setStringList('pendingActions', [...now, action]);
    notifyListeners();
  }

  Future<void> removePendingAction(String action) async {
    await reload();
    final now = pendingActions;
    if (!now.contains(action)) return;
    await _prefs.setStringList('pendingActions', [
      for (final a in now)
        if (a != action) a,
    ]);
    notifyListeners();
  }

  bool get askedExactAlarm => _prefs.getBool('askedExactAlarm') ?? false;
  set askedExactAlarm(bool v) => _put('askedExactAlarm', v);

  bool get askedBatteryOpt => _prefs.getBool('askedBatteryOpt') ?? false;
  set askedBatteryOpt(bool v) => _put('askedBatteryOpt', v);

  bool get askedNotifications => _prefs.getBool('askedNotifications') ?? false;
  set askedNotifications(bool v) => _put('askedNotifications', v);
}

/// An install from before `lastClientId` existed has a stored key but no id.
/// Derive it so a later join can tell "same account" from "different account".
/// Only for the legacy `prio1:` key (until Task 10).
Future<void> backfillLastClientId(
  AppSettings settings,
  SecretStore secrets,
  String Function(String key) keyClientId,
) async {
  if (settings.lastClientId != null) return;
  final key = await secrets.legacyKey.read();
  if (key == null) return;
  try {
    settings.lastClientId = keyClientId(key);
  } on Object {
    // A malformed stored key: leave it unset. Never report the key itself.
  }
}

/// An install from before the server setting existed syncs with the server
/// named in its key. Fill the setting from the stored key's URL, offline.
/// A set server wins. Only for the legacy `prio1:` key (until Task 10).
Future<void> backfillServerUrl(
  AppSettings settings,
  SecretStore secrets,
  EngineApi engine,
) async {
  if (settings.serverUrl != null) return;
  final key = await secrets.legacyKey.read();
  if (key == null) return;
  try {
    settings.serverUrl = engine.normalizeServer(engine.checkKey(key).url);
  } on Object {
    // A malformed key or URL: leave it unset (no sync). Never report the key.
  }
}
