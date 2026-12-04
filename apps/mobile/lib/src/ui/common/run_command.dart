import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../scope.dart';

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
  PrioScope scope,
  CommandDto cmd, {
  void Function(CommandFailure f)? failed,
}) async {
  try {
    final out = await scope.engine.exec(cmd);
    scope.sync.onLocalEdit();
    scope.views.refresh();
    return out;
  } on PrioException catch (e) {
    failed?.call(CommandFailure(e.kind, e.message));
  } on Object catch (e) {
    failed?.call(CommandFailure('unknown', '$e'));
  }
  return null;
}
