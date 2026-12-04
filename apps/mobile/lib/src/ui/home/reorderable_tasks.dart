import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../../rust/api/types.dart';
import '../../util/moves.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';
import '../theme.dart';
import 'task_row.dart';

/// A list's open tasks. When [enabled] (the list's sort is My order) a
/// long-press lifts a row; dragging up or down reorders, right by one indent
/// step makes it a subtask of the row above, left outdents. The row is only
/// lifted: where it lands is [computeDrop]'s mapping to a `MoveTask`, and the
/// core decides whether that is allowed. A long-press (not a plain fling)
/// starts the drag, so the pager still switches tabs on a fling.
class ReorderableTasks extends StatefulWidget {
  const ReorderableTasks({
    super.key,
    required this.listKey,
    required this.open,
    required this.enabled,
  });

  final ListKeyDto listKey;
  final List<TaskNodeDto> open;
  final bool enabled;

  @override
  State<ReorderableTasks> createState() => _ReorderableTasksState();
}

class _ReorderableTasksState extends State<ReorderableTasks> {
  final _stack = GlobalKey();
  final _keys = <String, GlobalKey>{};

  String? _active;
  bool _activeIsSub = false;
  double _dx = 0, _dy = 0;
  double _slotTop = 0, _slotHeight = 0;
  MoveToDto? _target;
  double? _lineY;

  GlobalKey _keyOf(String id) => _keys.putIfAbsent(id, GlobalKey.new);

  List<DropRow> get _rows => flatRows(widget.open);

  @override
  void didUpdateWidget(ReorderableTasks old) {
    super.didUpdateWidget(old);
    final a = _active;
    if (a != null && (!widget.enabled || !_rows.any((r) => r.id == a))) {
      _clear();
    }
  }

  void _clear() {
    _active = null;
    _dx = _dy = 0;
    _target = null;
    _lineY = null;
  }

  /// A row's vertical extent in the stack's coordinates.
  (double, double)? _extent(String id) {
    final box = _keyOf(id).currentContext?.findRenderObject();
    final stack = _stack.currentContext?.findRenderObject();
    if (box is! RenderBox || stack is! RenderBox || !box.attached) return null;
    final top = stack.globalToLocal(box.localToGlobal(Offset.zero)).dy;
    return (top, top + box.size.height);
  }

  void _start(String id, bool isSub) {
    final e = _extent(id);
    if (e == null) return;
    HapticFeedback.mediumImpact();
    setState(() {
      _active = id;
      _activeIsSub = isSub;
      _slotTop = e.$1;
      _slotHeight = e.$2 - e.$1;
      _dx = _dy = 0;
      _target = null;
      _lineY = null;
    });
  }

  void _move(Offset fromOrigin, Offset global) {
    final id = _active;
    if (id == null) return;
    final stack = _stack.currentContext?.findRenderObject();
    if (stack is! RenderBox) return;
    final y = stack.globalToLocal(global).dy;
    final rows = _rows;
    String? over;
    double? lineY;
    final fromIdx = rows.indexWhere((r) => r.id == id);
    for (var i = 0; i < rows.length; i++) {
      final e = _extent(rows[i].id);
      if (e == null) continue;
      if (y < e.$2 || i == rows.length - 1 && y <= e.$2) {
        over = rows[i].id;
        lineY = i > fromIdx ? e.$2 : e.$1;
        break;
      }
    }
    if (over == null) {
      // Below the last row.
      final last = _extent(rows.last.id);
      lineY = last?.$2;
    }
    final to = computeDrop(
      rows: rows,
      activeId: id,
      activeDepth: _activeIsSub ? 1 : 0,
      list: widget.listKey,
      overId: over,
      dx: fromOrigin.dx,
    );
    setState(() {
      _dx = fromOrigin.dx;
      _dy = fromOrigin.dy;
      _target = to;
      _lineY = to == null ? null : lineY;
    });
  }

  Future<void> _end() async {
    final id = _active, to = _target;
    if (id == null) return;
    final scope = PrioScope.of(context);
    final messenger = ScaffoldMessenger.of(context);
    setState(_clear);
    if (to == null) return;
    await runCommand(
      scope,
      CommandDto.moveTask(id: id, to: to),
      failed: (f) => showNote(
        messenger,
        f.kind == 'invalid_input' ? f.message : 'Couldn\'t move the task',
      ),
    );
  }

  Widget _slot(TaskItemDto t, {required bool isSub}) {
    final lifted = _active == t.id;
    final row = TaskRow(t, isSubtask: isSub);
    final child = KeyedSubtree(
      key: _keyOf(t.id),
      // The lifted copy is drawn on top; its slot keeps the space.
      child: lifted ? Opacity(opacity: 0, child: row) : row,
    );
    if (!widget.enabled) return child;
    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onLongPressStart: (_) => _start(t.id, isSub),
      onLongPressMoveUpdate: (d) => _move(d.offsetFromOrigin, d.globalPosition),
      onLongPressEnd: (_) => _end(),
      onLongPressCancel: () => setState(_clear),
      child: child,
    );
  }

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final active = _active;
    TaskItemDto? lifted;
    if (active != null) {
      for (final n in widget.open) {
        if (n.task.id == active) lifted = n.task;
        for (final sub in n.subtasks) {
          if (sub.id == active) lifted = sub;
        }
      }
    }
    return Stack(
      key: _stack,
      clipBehavior: Clip.none,
      children: [
        Column(
          children: [
            for (final n in widget.open) ...[
              _slot(n.task, isSub: false),
              for (final sub in n.subtasks) _slot(sub, isSub: true),
            ],
          ],
        ),
        if (lifted != null && _lineY != null)
          Positioned(
            left: 16,
            right: 16,
            top: _lineY! - 1,
            child: IgnorePointer(child: Container(height: 2, color: s.primary)),
          ),
        if (lifted != null)
          Positioned(
            left: 0,
            right: 0,
            top: _slotTop + _dy,
            height: _slotHeight,
            child: IgnorePointer(
              child: Transform.translate(
                offset: Offset(_dx.clamp(-indentPx * 1.5, indentPx * 1.5), 0),
                child: Material(
                  key: const ValueKey('lifted-row'),
                  elevation: 8,
                  borderRadius: BorderRadius.circular(12),
                  color: Color.alphaBlend(
                    s.primary.withValues(alpha: 0.12),
                    cardColor(s),
                  ),
                  clipBehavior: Clip.antiAlias,
                  child: TaskRow(lifted, isSubtask: _activeIsSub),
                ),
              ),
            ),
          ),
      ],
    );
  }
}
