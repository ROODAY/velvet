import 'package:flutter/material.dart';

/// A snackbar with an "Undo" action, about four seconds. Replaces any showing.
void showUndoSnackbar(
  ScaffoldMessengerState messenger,
  String message,
  VoidCallback onUndo,
) {
  messenger
    ..clearSnackBars()
    ..showSnackBar(
      SnackBar(
        content: Text(message),
        duration: const Duration(seconds: 4),
        // A snackbar with an action stays until dismissed unless told not to.
        persist: false,
        action: SnackBarAction(label: 'Undo', onPressed: onUndo),
      ),
    );
}

/// A plain message snackbar (an error, for instance).
void showNote(ScaffoldMessengerState messenger, String message) {
  messenger
    ..clearSnackBars()
    ..showSnackBar(SnackBar(content: Text(message)));
}
