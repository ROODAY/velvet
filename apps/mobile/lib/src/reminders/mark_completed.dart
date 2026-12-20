import '../core/engine.dart';
import '../state/sync_controller.dart';
import '../state/views.dart';
import '../ui/common/undo_snackbar.dart';
import 'notifier.dart';

/// "Mark completed" on the notification with [payload].
Future<void> markCompleted(
  String payload, {
  required EngineApi engine,
  required SyncController sync,
  required ViewsController views,
}) async {
  // As in runCommand: it ends the Undo offer for an earlier command.
  dismissUndoSnackbar();
  await engine.exec(completeCommand(payload));
  dismissUndoSnackbar();
  sync.onLocalEdit();
  views.refresh();
}
