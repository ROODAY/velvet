import 'dart:convert';

import 'package:flutter_secure_storage/flutter_secure_storage.dart';

import '../rust/api/types.dart';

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

/// Where Prio 0.3.x kept its `prio1:` sync key. Cleanup only: nothing reads
/// it; a successful sign-in and forgetting or removing this device's account
/// delete it.
const _stale03Key = 'prioKey';

/// The only code that touches the device's secrets: the session token, the
/// encryption key and a pending key. They live only in secure storage, never
/// in `AppSettings`. Never log or print them.
class SecretStore {
  final SecretBackend _backend;

  /// The account session's bearer token.
  final Secret session;

  /// The account's encryption key (the 43-character raw form).
  final Secret encryptionKey;
  final PendingKeySecret pendingKey;

  SecretStore([SecretBackend? backend])
    : this._(backend ?? const SecureSecretBackend());

  SecretStore._(this._backend)
    : session = Secret._(_backend, 'session'),
      encryptionKey = Secret._(_backend, 'encryptionKey'),
      pendingKey = PendingKeySecret._(_backend);

  /// Deletes a stale 0.3.x `prio1:` key, if there is one.
  Future<void> deleteStale03Key() => _backend.delete(_stale03Key);

  /// Deletes every secret, the pending key and a stale 0.3.x key included.
  Future<void> clearAll() async {
    await session.delete();
    await encryptionKey.delete();
    await pendingKey.delete();
    await deleteStale03Key();
  }
}
