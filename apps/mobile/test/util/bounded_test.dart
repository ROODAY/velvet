import 'dart:async';

import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/util/bounded.dart';

void main() {
  test('returns the value of a step that finishes in time', () async {
    expect(
      await bounded('step', Future.value(3), const Duration(seconds: 1)),
      3,
    );
  });

  test('a step that never finishes ends with a TimeoutException', () {
    fakeAsync((async) {
      Object? error;
      final lines = <String>[];
      bounded<int>(
        'platform channel',
        Completer<int>().future,
        const Duration(seconds: 10),
        log: lines.add,
      ).catchError((Object e) {
        error = e;
        return 0;
      });
      async.elapse(const Duration(seconds: 9));
      expect(error, isNull);
      async.elapse(const Duration(seconds: 2));
      expect(error, isA<TimeoutException>());
      expect(lines.join('\n'), contains('platform channel'));
      expect(lines.join('\n'), contains('timed out'));
    });
  });

  test('a failing step passes its error through', () async {
    await expectLater(
      bounded<int>(
        'step',
        Future.error(StateError('x')),
        const Duration(seconds: 1),
      ),
      throwsStateError,
    );
  });
}
