import 'package:flutter/material.dart';

ScaffoldFeatureController<SnackBar, SnackBarClosedReason>? _active;

/// Hides the Undo snackbar if one is showing. Any new command calls this
/// first: Undo is global, so it must not outlive the command it belongs to.
void dismissUndoSnackbar() {
  final c = _active;
  _active = null;
  if (c == null) return;
  try {
    c.close();
  } on Object {
    // Its messenger is already gone.
  }
}

/// A snackbar with an "Undo" action, five seconds. Replaces any showing.
void showUndoSnackbar(
  ScaffoldMessengerState messenger,
  String message,
  VoidCallback onUndo,
) {
  dismissUndoSnackbar();
  messenger.clearSnackBars();
  final controller = messenger.showSnackBar(
    SnackBar(
      content: Text(message),
      duration: const Duration(seconds: 5),
      // A snackbar with an action stays until dismissed unless told not to.
      persist: false,
      action: SnackBarAction(label: 'Undo', onPressed: onUndo),
    ),
  );
  _active = controller;
  controller.closed.then((_) {
    if (identical(_active, controller)) _active = null;
  });
}

/// [showNote], once no Undo is offered: for news the person didn't ask for,
/// which mustn't take the button away early.
Future<void> showNoteAfterUndo(
  ScaffoldMessengerState messenger,
  String message,
) async {
  for (var c = _active; c != null; c = _active) {
    await c.closed;
    if (identical(_active, c)) _active = null;
  }
  if (messenger.mounted) showNote(messenger, message);
}

/// A plain message snackbar (an error, for instance).
void showNote(ScaffoldMessengerState messenger, String message) {
  messenger
    ..clearSnackBars()
    ..showSnackBar(
      SnackBar(
        content: Text(message),
        // A long one (what a key change left out) needs time to read.
        duration: Duration(seconds: message.length > 100 ? 10 : 4),
      ),
    );
}
