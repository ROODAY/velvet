import 'package:prio/src/state/clock.dart';
import 'package:prio/src/state/secret_store.dart';

/// An in-memory [SecretBackend], so tests need no platform channel. [log]
/// records every write and delete as `write:<name>` or `delete:<name>`.
class MemorySecretBackend implements SecretBackend {
  final Map<String, String> values;
  final List<String> log = [];

  MemorySecretBackend([Map<String, String>? initial]) : values = {...?initial};

  /// A backend holding only the legacy `prio1:` key [key] (if any).
  factory MemorySecretBackend.legacy(String? key) =>
      MemorySecretBackend({LegacyKeySecret.name: ?key});

  /// The legacy `prio1:` key stored, if any.
  String? get legacyKey => values[LegacyKeySecret.name];

  @override
  Future<String?> read(String name) async => values[name];

  @override
  Future<void> write(String name, String value) async {
    log.add('write:$name');
    values[name] = value;
  }

  @override
  Future<void> delete(String name) async {
    log.add('delete:$name');
    values.remove(name);
  }
}

/// A [Clock] the test moves by hand.
class FakeClock implements Clock {
  DateTime _now;
  FakeClock(this._now);

  void set(DateTime t) => _now = t;

  @override
  DateTime now() => _now;
}

/// A [SecretBackend] whose reads fail like a broken platform channel.
class ThrowingSecretBackend implements SecretBackend {
  @override
  Future<String?> read(String name) async => throw Exception('platform error');

  @override
  Future<void> write(String name, String value) async {}

  @override
  Future<void> delete(String name) async {}
}
