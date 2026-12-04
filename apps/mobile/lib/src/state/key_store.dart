import 'package:flutter_secure_storage/flutter_secure_storage.dart';

/// Where the sync key is kept. Injectable so unit tests need no platform
/// channel.
abstract class KeyBackend {
  Future<String?> read();
  Future<void> write(String key);
  Future<void> clear();
}

const _keyName = 'prioKey';

class SecureKeyBackend implements KeyBackend {
  final FlutterSecureStorage _storage;
  const SecureKeyBackend([this._storage = const FlutterSecureStorage()]);

  @override
  Future<String?> read() => _storage.read(key: _keyName);

  @override
  Future<void> write(String key) => _storage.write(key: _keyName, value: key);

  @override
  Future<void> clear() => _storage.delete(key: _keyName);
}

/// The only code that touches the `prio1:` sync key. Never log or print it.
class KeyStore {
  final KeyBackend _backend;

  KeyStore([KeyBackend? backend])
    : _backend = backend ?? const SecureKeyBackend();

  Future<String?> read() => _backend.read();
  Future<void> write(String key) => _backend.write(key);
  Future<void> clear() => _backend.clear();
}
