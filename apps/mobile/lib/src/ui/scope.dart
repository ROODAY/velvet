import 'package:flutter/widgets.dart';

import '../core/engine.dart';
import '../rust/api/types.dart';
import '../state/clock.dart';
import '../state/settings.dart';
import '../state/sync_controller.dart';
import '../state/views.dart';

/// What the rows and sheets do when touched. Task 5 supplies the real ones
/// (complete with the Undo snackbar, star, add sheet, sort and list menus);
/// until then each is a no-op, so the screens render without them.
class TaskActions {
  const TaskActions({
    this.onComplete,
    this.onUncomplete,
    this.onToggleStar,
    this.onNewTask,
    this.onSortOrder,
    this.onListMenu,
  });

  final void Function(TaskItemDto task)? onComplete;
  final void Function(TaskItemDto task)? onUncomplete;
  final void Function(TaskItemDto task)? onToggleStar;
  final VoidCallback? onNewTask;

  /// The "Change sort order" button; null key = the Starred tab.
  final void Function(ListKeyDto? list)? onSortOrder;

  /// The "More options" button.
  final void Function(ListKeyDto list)? onListMenu;
}

/// The app's long-lived objects, for any widget below the router.
class PrioScope extends InheritedWidget {
  const PrioScope({
    super.key,
    required this.engine,
    required this.settings,
    required this.views,
    required this.sync,
    required this.clock,
    this.actions = const TaskActions(),
    required super.child,
  });

  final EngineApi engine;
  final AppSettings settings;
  final ViewsController views;
  final SyncController sync;
  final Clock clock;
  final TaskActions actions;

  static PrioScope of(BuildContext context) {
    final s = context.dependOnInheritedWidgetOfExactType<PrioScope>();
    assert(s != null, 'No PrioScope above this context');
    return s!;
  }

  @override
  bool updateShouldNotify(PrioScope old) =>
      engine != old.engine ||
      settings != old.settings ||
      views != old.views ||
      sync != old.sync ||
      clock != old.clock ||
      actions != old.actions;
}
