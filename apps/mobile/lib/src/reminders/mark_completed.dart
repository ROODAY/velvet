import '../core/engine.dart';
import '../rust/api/types.dart';
import '../state/sync_controller.dart';
import '../state/views.dart';
import '../ui/common/undo_snackbar.dart';

/// A notification's "Mark completed".
Future<void> markCompleted(
  String id, {
  required EngineApi engine,
  required SyncController sync,
  required ViewsController views,
}) async {
  // As in runCommand: it ends the Undo offer for an earlier command.
  dismissUndoSnackbar();
  await engine.exec(CommandDto.complete(id: id));
  dismissUndoSnackbar();
  sync.onLocalEdit();
  views.refresh();
}
