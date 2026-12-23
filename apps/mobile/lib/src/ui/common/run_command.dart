import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../scope.dart';
import 'undo_snackbar.dart';

/// What a failed command was, for the caller to show. Matched on [kind].
class CommandFailure {
  const CommandFailure(this.kind, this.message);
  final String kind;
  final String message;
}

/// Sends [cmd] to the engine; on success schedules a sync and refreshes the
/// views. Returns the output, or throws nothing: a failure comes back as
/// [CommandFailure] through [failed], whatever was thrown.
Future<CommandOutputDto?> runCommand(
  VelvetScope scope,
  CommandDto cmd, {
  void Function(CommandFailure f)? failed,
}) async {
  // A new command ends the Undo offer for the previous one.
  dismissUndoSnackbar();
  try {
    final out = await scope.engine.exec(cmd);
    // One sent earlier may have answered, and offered its Undo, only while
    // this one waited.
    dismissUndoSnackbar();
    scope.sync.onLocalEdit();
    scope.views.refresh();
    return out;
  } on VelvetException catch (e) {
    failed?.call(CommandFailure(e.kind, e.message));
  } on Object catch (e) {
    failed?.call(CommandFailure('unknown', '$e'));
  }
  return null;
}

/// Sends `Undo`. It works after a sync too, and is refused when the change
/// was changed elsewhere since. Quiet on success; says so otherwise.
/// True when it was undone.
Future<bool> undoLast(
  VelvetScope scope,
  ScaffoldMessengerState messenger,
) async {
  final out = await runCommand(
    scope,
    const CommandDto.undo(),
    failed: (_) => showNote(messenger, "Couldn't undo"),
  );
  if (out is CommandOutputDto_Undone && !out.field0) {
    showNote(messenger, "Couldn't undo");
    return false;
  }
  return out != null;
}
