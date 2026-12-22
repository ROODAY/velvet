import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

import '../../rust/api/types.dart';
import '../motion.dart';

/// A task completed here with its row's circle, kept on screen until [until];
/// [successor] is its next occurrence (a repeating task), hidden meanwhile.
class Held {
  const Held(this.item, this.until, [this.successor]);

  final TaskItemDto item;
  final DateTime until;
  final String? successor;
}

TaskItemDto _done(TaskItemDto t) => t.completed
    ? t
    : TaskItemDto(
        id: t.id,
        title: t.title,
        details: t.details,
        list: t.list,
        parent: t.parent,
        when: t.when,
        overdue: t.overdue,
        deadline: t.deadline,
        starred: t.starred,
        completed: true,
        completedAt: t.completedAt,
        repeat: t.repeat,
        repeatText: t.repeatText,
        next: t.next,
        nag: t.nag,
        priority: t.priority,
        tags: t.tags,
        created: t.created,
      );

/// Every task id among [nodes], subtasks included.
Set<String> idsOf(List<TaskNodeDto> nodes) => {
  for (final n in nodes) ...[n.task.id, for (final s in n.subtasks) s.id],
};

/// [next] with each held task that is missing from it put back where it was
/// in [prev] (after the nearest earlier row of [prev] that is still there;
/// first when none is), marked completed; successors of held tasks removed. A
/// held task present in [next] (undo) is not duplicated. A held top-level task
/// comes back with the subtasks it had in [prev], a held subtask under its
/// parent. Date headings stay one per group, above its first row (a copy's or
/// not). Returns [next] itself when nothing changes, and a copy already in
/// [prev] keeps its object. O(prev + next) (the web's twin is
/// `src/motion/held.ts`).
List<TaskNodeDto> withHeld(
  List<TaskNodeDto> prev,
  List<TaskNodeDto> next,
  Map<String, Held> held,
) {
  if (held.isEmpty) return next;
  final successors = {
    for (final h in held.values)
      if (h.successor != null) h.successor!,
  };
  final inNext = idsOf(next);
  bool missing(String id) => held.containsKey(id) && !inNext.contains(id);
  final wanted = prev.any(
    (n) => missing(n.task.id) || n.subtasks.any((s) => missing(s.id)),
  );
  final hides = successors.any(inNext.contains);
  if (!wanted && !hides) return next;

  var out = next;
  if (hides) {
    out = [
      for (final n in next)
        if (!successors.contains(n.task.id))
          n.subtasks.any((s) => successors.contains(s.id))
              ? TaskNodeDto(
                  task: n.task,
                  subtasks: [
                    for (final s in n.subtasks)
                      if (!successors.contains(s.id)) s,
                  ],
                  openSubtasks: n.openSubtasks,
                  hasSubtasks: n.hasSubtasks,
                  heading: n.heading,
                )
              : n,
    ];
  }
  if (!wanted) return out;

  // Top-level copies, in prev's order, each after the nearest earlier row of
  // prev that is in the result: grouped by the row they follow (null: before
  // the first), then put in with one pass over the rows.
  final inOut = {for (final n in out) n.task.id};
  final follow = <String?, List<TaskNodeDto>>{};
  // Each copy's date group: the nearest heading at or above it in prev.
  final group = Map<TaskNodeDto, HeadingDto?>.identity();
  String? anchor;
  HeadingDto? heading;
  for (final p in prev) {
    if (p.heading != null) heading = p.heading;
    if (inOut.contains(p.task.id)) {
      anchor = p.task.id;
      continue;
    }
    if (!missing(p.task.id)) continue;
    final subtasks = [
      for (final s in p.subtasks)
        if (!inNext.contains(s.id)) s,
    ];
    final unchanged =
        p.task.completed &&
        subtasks.length == p.subtasks.length &&
        subtasks.every((s) => s.completed);
    final copy = unchanged
        ? p
        : TaskNodeDto(
            task: _done(p.task),
            subtasks: [for (final s in subtasks) _done(s)],
            openSubtasks: p.openSubtasks,
            hasSubtasks: p.hasSubtasks,
            heading: p.heading,
          );
    group[copy] = heading;
    (follow[anchor] ??= []).add(copy);
  }
  // Rows still shown whose held subtasks go back under them.
  final parents = <String, TaskNodeDto>{
    for (final p in prev)
      if (inNext.contains(p.task.id) && p.subtasks.any((s) => missing(s.id)))
        p.task.id: p,
  };

  // One heading per date group, above its first row (so no two rows share a
  // `heading:<label>` key): a copy carries its group's heading, and a heading
  // already shown above (a copy took it over, or a row of next that the
  // copies now come before) is dropped.
  final result = <TaskNodeDto>[];
  final shown = <HeadingDto>{};
  void push(TaskNodeDto n, HeadingDto? h) {
    final want = h != null && shown.add(h) ? h : null;
    result.add(
      want == n.heading
          ? n
          : TaskNodeDto(
              task: n.task,
              subtasks: n.subtasks,
              openSubtasks: n.openSubtasks,
              hasSubtasks: n.hasSubtasks,
              heading: want,
            ),
    );
  }

  for (final c in follow[null] ?? const <TaskNodeDto>[]) {
    push(c, group[c]);
  }
  for (final n in out) {
    final p = parents[n.task.id];
    push(p != null ? _withSubtasks(n, p, missing) : n, n.heading);
    for (final c in follow[n.task.id] ?? const <TaskNodeDto>[]) {
      push(c, group[c]);
    }
  }
  return result;
}

/// [n] with the subtasks of [p] that are [missing] put back, each after the
/// nearest earlier subtask still there.
TaskNodeDto _withSubtasks(
  TaskNodeDto n,
  TaskNodeDto p,
  bool Function(String) missing,
) {
  final subtasks = [...n.subtasks];
  var after = -1;
  for (final s in p.subtasks) {
    final i = subtasks.indexWhere((x) => x.id == s.id);
    if (i >= 0) {
      after = i;
    } else if (missing(s.id)) {
      subtasks.insert(++after, _done(s));
    }
  }
  return TaskNodeDto(
    task: n.task,
    subtasks: subtasks,
    openSubtasks: n.openSubtasks,
    hasSubtasks: n.hasSubtasks,
    heading: n.heading,
  );
}

/// [next] with the items of [prev] that are missing from it and [keep] put
/// back where they were: each after the nearest earlier item of [prev] that
/// is in [next] (first when none is). Items are matched by [key]. Returns
/// [next] itself when nothing is put back. For the views whose rows aren't
/// [TaskNodeDto]s (search, the agenda), a level at a time.
List<T> keepInPlace<T>(
  List<T> prev,
  List<T> next,
  Object Function(T) key,
  bool Function(T) keep,
) {
  final inNext = {for (final n in next) key(n)};
  final follow = <Object?, List<T>>{};
  Object? anchor;
  var any = false;
  for (final p in prev) {
    final k = key(p);
    if (inNext.contains(k)) {
      anchor = k;
    } else if (keep(p)) {
      (follow[anchor] ??= []).add(p);
      any = true;
    }
  }
  if (!any) return next;
  return [
    ...?follow[null],
    for (final n in next) ...[n, ...?follow[key(n)]],
  ];
}

/// The successors of [held]'s tasks: hidden while their task is held.
Set<String> successorsOf(Map<String, Held> held) => {
  for (final h in held.values)
    if (h.successor != null) h.successor!,
};

const Map<String, Held> _none = {};

/// The app's holds: tasks completed with their row's circle stay on screen
/// for [Motion.hold] from the tap. A list asks [select] which holds matter to
/// its rows, so a hold that starts or ends redraws only the lists it touches.
class HeldController extends ChangeNotifier {
  Map<String, Held> _held = _none;
  final _timers = <String, Timer>{};

  /// Held tasks some list has drawn as a copy: one seen in a list again after
  /// that is back (an undo, a sync), and its hold ends.
  final _gone = <String>{};

  Map<String, Held> get held => _held;

  /// Keeps [item] on screen for [Motion.hold] from now. Call with [successor]
  /// null at the tap; once the `Complete` command answers, call again with its
  /// successor, which joins the hold already running (its end unchanged). The
  /// caller doesn't call it with reduced motion.
  void hold(TaskItemDto item, String? successor) {
    final id = item.id;
    if (successor != null) {
      final cur = _held[id];
      if (cur == null) return;
      _set({..._held, id: Held(cur.item, cur.until, successor)});
      return;
    }
    _gone.remove(id);
    _timers.remove(id)?.cancel();
    // Only this hold's end: completing it again (after an undo) starts anew.
    _timers[id] = Timer(Motion.hold, () => release(id));
    _set({..._held, id: Held(item, DateTime.now().add(Motion.hold))});
  }

  void release(String id) {
    _gone.remove(id);
    _timers.remove(id)?.cancel();
    if (!_held.containsKey(id)) return;
    _set({..._held}..remove(id));
  }

  void _set(Map<String, Held> held) {
    _held = held.isEmpty ? _none : held;
    notifyListeners();
  }

  /// The holds that matter to a list whose rows were [rowIds] and whose open
  /// tasks are now [openIds]: a held task it showed that is missing from
  /// [openIds] (it draws a copy), one it drew as a copy that is back in
  /// [openIds] (to release), and one whose successor is in [openIds] (to
  /// hide). [last] is the list's last answer, returned again when the same
  /// holds matter, so the list isn't drawn again.
  Map<String, Held> select(
    Set<String> rowIds,
    Set<String> openIds,
    Map<String, Held> last,
  ) {
    Map<String, Held>? out;
    _held.forEach((id, h) {
      final s = h.successor;
      if ((rowIds.contains(id) && !openIds.contains(id)) ||
          (_gone.contains(id) && openIds.contains(id)) ||
          (s != null && openIds.contains(s))) {
        (out ??= {})[id] = h;
      }
    });
    final o = out;
    if (o == null) return _none;
    if (o.length == last.length &&
        o.entries.every((e) => identical(last[e.key], e.value))) {
      return last;
    }
    return o;
  }

  /// After a list's merge with [held] (from [select]): a held task missing
  /// from its [openIds] was drawn as a copy; one of those back among them
  /// ends its hold (after this frame, as lists may be building), so a later
  /// delete or move doesn't bring a checked copy back.
  void seen(Map<String, Held> held, Set<String> openIds) {
    for (final id in held.keys) {
      if (!openIds.contains(id)) {
        _gone.add(id);
      } else if (_gone.contains(id)) {
        final h = held[id];
        final binding = SchedulerBinding.instance;
        binding.addPostFrameCallback((_) {
          if (identical(_held[id], h)) release(id);
        });
        binding.ensureVisualUpdate();
      }
    }
  }

  @override
  void dispose() {
    for (final t in _timers.values) {
      t.cancel();
    }
    _timers.clear();
    super.dispose();
  }
}

/// One list's rows with its held copies, for a State that listens to a
/// [HeldController]: [update] when the list's open tasks change, and when
/// [touched] says a change of the holds matters to it.
class HeldRows {
  HeldRows(this.controller);

  final HeldController controller;

  /// The rows to draw: the open tasks with the held copies.
  List<TaskNodeDto> rows = const [];

  /// The ids of the open tasks (not the copies).
  Set<String> openIds = const {};

  /// The ids of the copies in [rows].
  Set<String> copies = const {};

  Set<String> _rowIds = const {};
  Map<String, Held> _used = _none;

  List<TaskNodeDto> update(List<TaskNodeDto> open) {
    openIds = idsOf(open);
    _used = controller.select(_rowIds, openIds, _used);
    rows = withHeld(rows, open, _used);
    if (identical(rows, open)) {
      _rowIds = openIds;
      copies = const {};
    } else {
      _rowIds = idsOf(rows);
      copies = _rowIds.difference(openIds);
    }
    controller.seen(_used, openIds);
    return rows;
  }

  /// Whether the holds changed in a way that matters to these rows.
  bool get touched =>
      !identical(controller.select(_rowIds, openIds, _used), _used);
}
