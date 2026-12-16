import 'package:flutter/material.dart';

import '../../state/sync_controller.dart';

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

/// A snackbar with an "Undo" action, about four seconds. Replaces any showing.
/// Sync is held while it shows (the core can only undo what has not been
/// synced) and runs once it closes, however it closes.
void showUndoSnackbar(
  ScaffoldMessengerState messenger,
  SyncController sync,
  String message,
  VoidCallback onUndo,
) {
  dismissUndoSnackbar();
  messenger.clearSnackBars();
  final release = sync.hold();
  final controller = messenger.showSnackBar(
    SnackBar(
      content: Text(message),
      duration: const Duration(seconds: 4),
      // A snackbar with an action stays until dismissed unless told not to.
      persist: false,
      action: SnackBarAction(label: 'Undo', onPressed: onUndo),
    ),
  );
  _active = controller;
  controller.closed.then((_) {
    if (identical(_active, controller)) _active = null;
    release();
  });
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
