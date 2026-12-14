import 'package:flutter/foundation.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

import '../core/engine.dart' show VelvetException;
import 'notifier.dart';

/// What to do with a tap or action on one of our notifications. The payload
/// is the task id.
class NotificationResponder {
  const NotificationResponder({
    required this.openTask,
    required this.reschedule,
    required this.complete,
    this.dismiss,
  });

  /// Tap on the notification: show the task.
  final void Function(String taskId) openTask;

  /// "Reschedule": show the chooser.
  final void Function(String taskId) reschedule;

  /// "Mark completed", when it reaches the running app (normally it goes to
  /// [reminderBackgroundHandler]).
  final Future<void> Function(String taskId) complete;

  /// Removes the notification a tapped action belongs to (the plugin only
  /// does this for background actions).
  final Future<void> Function(int notificationId)? dismiss;

  /// "Mark completed" in the running app: a failure (a task gone, a store
  /// error) is logged by kind or type, never an unhandled error.
  void _complete(String id) {
    complete(id).catchError((Object e) {
      debugPrint(
        'Mark completed failed: ${e is VelvetException ? e.kind : e.runtimeType}',
      );
    });
  }

  void handle(NotificationResponse r) {
    final id = r.payload;
    if (id == null || id.isEmpty) return;
    switch (r.notificationResponseType) {
      case NotificationResponseType.selectedNotification:
        openTask(id);
      case NotificationResponseType.selectedNotificationAction:
        final n = r.id;
        if (n != null) dismiss?.call(n);
        switch (r.actionId) {
          case actionComplete:
            _complete(id);
          case actionReschedule:
            reschedule(id);
        }
      case NotificationResponseType.notificationDismissed:
        break;
    }
  }
}
