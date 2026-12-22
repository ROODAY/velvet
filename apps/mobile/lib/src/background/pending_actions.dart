import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../reminders/notifier.dart';
import '../state/settings.dart';
import '../ui/common/undo_snackbar.dart';
import '../widgets/home_widgets.dart';

/// The `pendingActions` entry for "Mark completed" on the notification with
/// [payload].
String completeAction(String payload) => 'complete:$payload';

/// Runs the actions a background run could not (the engine did not open in
/// time), and the completions tapped in a widget whose own run never came or was
/// killed; each at most once: the list is de-duplicated, an action is removed
/// once it ran or its task no longer exists, and kept for the next time on any
/// other failure. Never throws. Returns how many ran.
Future<int> replayPendingActions(
  EngineApi engine,
  AppSettings settings, {
  Future<List<String>> Function() taps = widgetTaps,
  Future<void> Function(String key) tapDone = widgetTapDone,
}) async {
  var ran = 0;
  try {
    await settings.reload();
    final actions = {
      ...settings.pendingActions,
      ...(await taps()).map(completeAction),
    };
    for (final action in actions) {
      if (!action.startsWith('complete:')) {
        await settings.removePendingAction(action);
        continue;
      }
      final payload = action.substring('complete:'.length);
      try {
        // As in runCommand: it ends the Undo offer for an earlier command.
        dismissUndoSnackbar();
        await engine.exec(completeCommand(payload));
        dismissUndoSnackbar();
        ran++;
        await settings.removePendingAction(action);
        // It may have been a widget's; only its mark waits for this.
        unawaited(tapDone(payload));
      } on VelvetException catch (e) {
        debugPrint('pending action failed: ${e.kind}');
        // A task that is gone (or an id that is not one) never will work.
        if (e.kind == 'not_found' || e.kind == 'invalid_input') {
          await settings.removePendingAction(action);
          unawaited(tapDone(payload));
        }
      }
    }
  } on Object catch (e) {
    debugPrint('pending actions failed: ${e.runtimeType}');
  }
  return ran;
}
