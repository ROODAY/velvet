import '../core/engine.dart';
import 'common/run_command.dart' show CommandFailure;

/// A failed core call as text for the person (the web's `errorText`): an
/// `invalid_input` message (a raw lowercase fragment) reads as a sentence,
/// capitalised and ended with a full stop unless it already ends in `.`, `!`
/// or `?`; any other error keeps its message.
String errorSentence(VelvetException f) => _text(f.kind, f.message);

/// [errorSentence] for a failed command ([CommandFailure]).
String failureSentence(CommandFailure f) => _text(f.kind, f.message);

String _text(String kind, String m) {
  if (kind != 'invalid_input' || m.isEmpty) return m;
  final t = m[0].toUpperCase() + m.substring(1);
  return RegExp(r'[.!?]$').hasMatch(t) ? t : '$t.';
}
