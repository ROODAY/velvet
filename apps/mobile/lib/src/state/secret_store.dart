import 'dart:convert';

import 'package:flutter_secure_storage/flutter_secure_storage.dart';

import '../rust/api/types.dart';
import 'settings.dart';

/// Where the secrets are kept, by name. Injectable so unit tests need no
/// platform channel.
abstract class SecretBackend {
  Future<String?> read(String name);
  Future<void> write(String name, String value);
  Future<void> delete(String name);
}

/// The platform's secure storage (the Android Keystore).
class SecureSecretBackend implements SecretBackend {
  final FlutterSecureStorage _storage;
  const SecureSecretBackend([this._storage = const FlutterSecureStorage()]);

  @override
  Future<String?> read(String name) => _storage.read(key: name);

  @override
  Future<void> write(String name, String value) =>
      _storage.write(key: name, value: value);

  @override
  Future<void> delete(String name) => _storage.delete(key: name);
}

/// One secret held as a string. Never log or print what it holds.
class Secret {
  final SecretBackend _backend;

  /// The entry's name in secure storage.
  final String name;

  const Secret._(this._backend, this.name);

  Future<String?> read() => _backend.read(name);
  Future<void> write(String value) => _backend.write(name, value);
  Future<void> delete() => _backend.delete(name);
}

/// This device's pending key: kept between a rotation's prepare and its
/// commit, and until it settles (see `session_sync.dart`). Stored as JSON
/// `{client_id, old_client_id, key}`.
class PendingKeySecret {
  final SecretBackend _backend;
  static const name = 'pendingKey';

  const PendingKeySecret._(this._backend);

  /// Null when there is none, or what is stored can't be read as one.
  Future<PendingKeyDto?> read() async {
    final raw = await _backend.read(name);
    if (raw == null) return null;
    try {
      final m = jsonDecode(raw) as Map<String, dynamic>;
      return PendingKeyDto(
        clientId: m['client_id'] as String,
        oldClientId: m['old_client_id'] as String,
        key: m['key'] as String,
      );
    } on Object {
      // Never report what was stored: it holds a key.
      return null;
    }
  }

  Future<void> write(PendingKeyDto p) => _backend.write(
    name,
    jsonEncode({
      'client_id': p.clientId,
      'old_client_id': p.oldClientId,
      'key': p.key,
    }),
  );

  Future<void> delete() => _backend.delete(name);
}

/// A 0.3.x device's `prio1:` key (`prioKey`). Read for the migration, then
/// deleted. Every write and delete keeps [AppSettings.hasLegacyKey] right.
class LegacyKeySecret {
  final SecretBackend _backend;
  final AppSettings _settings;
  static const name = 'prioKey';

  const LegacyKeySecret._(this._backend, this._settings);

  Future<String?> read() => _backend.read(name);

  /// Only the old onboarding (Create / Join) writes one, until Task 10
  /// removes it. With [deferFlag] the caller sets
  /// [AppSettings.hasLegacyKey] itself (which turns the mode synced) once it
  /// has left its page.
  Future<void> write(String key, {bool deferFlag = false}) async {
    await _backend.write(name, key);
    if (!deferFlag) _settings.hasLegacyKey = true;
  }

  Future<void> delete() async {
    await _backend.delete(name);
    _settings.hasLegacyKey = false;
  }

  /// Fills [AppSettings.hasLegacyKey] from what secure storage holds (once at
  /// startup, in the app and in a background run).
  Future<void> refreshFlag() async {
    final has = await _backend.read(name) != null;
    if (_settings.hasLegacyKey != has) _settings.hasLegacyKey = has;
    if (!_settings.legacyKeyChecked) _settings.legacyKeyChecked = true;
  }
}

/// The only code that touches the device's secrets: the session token, the
/// encryption key, a pending key and a legacy `prio1:` key. They live only in
/// secure storage, never in [AppSettings]. Never log or print them.
class SecretStore {
  /// The account session's bearer token.
  final Secret session;

  /// The account's encryption key (the 43-character raw form).
  final Secret encryptionKey;
  final PendingKeySecret pendingKey;
  final LegacyKeySecret legacyKey;

  SecretStore(AppSettings settings, [SecretBackend? backend])
    : this._(backend ?? const SecureSecretBackend(), settings);

  SecretStore._(SecretBackend b, AppSettings settings)
    : session = Secret._(b, 'session'),
      encryptionKey = Secret._(b, 'encryptionKey'),
      pendingKey = PendingKeySecret._(b),
      legacyKey = LegacyKeySecret._(b, settings);

  /// Deletes every secret, the pending key and the legacy key included.
  Future<void> clearAll() async {
    await session.delete();
    await encryptionKey.delete();
    await pendingKey.delete();
    await legacyKey.delete();
  }
}
