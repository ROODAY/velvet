import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';

void main() {
  // A failed library load must not be cached: the boot screen's "Try again"
  // runs the whole boot again and has to be able to load the library.
  test('init_failure_is_not_cached_so_retry_loads_again', () async {
    var calls = 0;
    Future<void> failing(_) async {
      calls++;
      throw StateError('no library');
    }

    await expectLater(initRust(load: failing), throwsStateError);
    expect(calls, 1);

    var ok = 0;
    await initRust(load: (_) async => ok++);
    expect(ok, 1);
    // Success is kept: no third load.
    await initRust(load: (_) async => ok++);
    expect(ok, 1);
  });
}
