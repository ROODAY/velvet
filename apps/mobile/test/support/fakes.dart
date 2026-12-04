import 'package:prio/src/state/clock.dart';
import 'package:prio/src/state/key_store.dart';

/// An in-memory [KeyBackend], so tests need no platform channel.
class MemoryKeyBackend implements KeyBackend {
  String? value;
  MemoryKeyBackend([this.value]);

  @override
  Future<String?> read() async => value;

  @override
  Future<void> write(String key) async => value = key;

  @override
  Future<void> clear() async => value = null;
}

/// A [Clock] the test moves by hand.
class FakeClock implements Clock {
  DateTime _now;
  FakeClock(this._now);

  void set(DateTime t) => _now = t;

  @override
  DateTime now() => _now;
}

/// A [KeyBackend] whose reads fail like a broken platform channel.
class ThrowingKeyBackend implements KeyBackend {
  @override
  Future<String?> read() async => throw Exception('platform error');

  @override
  Future<void> write(String key) async {}

  @override
  Future<void> clear() async {}
}
