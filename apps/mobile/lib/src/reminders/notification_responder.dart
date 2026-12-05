import 'package:flutter_local_notifications/flutter_local_notifications.dart';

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
            complete(id);
          case actionReschedule:
            reschedule(id);
        }
      case NotificationResponseType.notificationDismissed:
        break;
    }
  }
}
