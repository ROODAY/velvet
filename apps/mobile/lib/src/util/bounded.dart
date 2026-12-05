import 'dart:async';

import 'package:flutter/foundation.dart';

/// Awaits [step] for at most [limit]. A step that never answers (a platform
/// channel that never replies, a lock that is never released) ends with a
/// [TimeoutException] and a log line naming it, instead of holding the app on
/// its splash screen or a sync forever. Only [what] is logged, never values.
Future<T> bounded<T>(
  String what,
  Future<T> step,
  Duration limit, {
  void Function(String) log = _print,
}) {
  return step.timeout(
    limit,
    onTimeout: () {
      log('boot: $what timed out after ${limit.inSeconds}s');
      throw TimeoutException('$what timed out', limit);
    },
  );
}

void _print(String line) => debugPrint(line);
