import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';

import '../../rust/api/types.dart';
import '../../util/moves.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../error_text.dart';
import '../scope.dart';
import '../theme.dart';
import 'task_row.dart';

/// A list's card (header, open tasks, then the completed card), as one lazy
/// scroll view for lists of any size: rows are built as they scroll in.
///
/// When [enabled] (the list's sort is My order) a long-press lifts a row;
/// dragging up or down reorders, right by one indent step makes it a subtask
/// of the row above, left outdents. The row is only lifted: where it lands is
/// [computeDrop]'s mapping (on the flat row data, pure) to a `MoveTask`, and
/// the core decides whether that is allowed. A long-press (not a plain fling)
/// starts the drag, so the pager still switches tabs on a fling.
///
/// Only the rows near the screen exist, so the drop target is found from the
/// rows that are built: the pointer is always over one of them (or over the
/// card's header/footer, which means the first row / below the last). No
/// estimated heights are needed. While a row is lifted the pointer is tracked
/// by a [Listener] above the scroll view (a row that scrolls away is disposed
/// together with its gesture detector), and a ticker scrolls the list when the
/// pointer is near the top or bottom edge.
class ReorderableTasks extends StatefulWidget {
  const ReorderableTasks({
    super.key,
    required this.listKey,
    required this.open,
    required this.enabled,
    required this.header,
    this.empty,
    this.completed,
  });

  final ListKeyDto listKey;
  final List<TaskNodeDto> open;
  final bool enabled;

  /// The card's title row.
  final Widget header;

  /// Shown in the card instead of rows when there are no open tasks.
  final Widget? empty;

  /// The Completed card, below the list card.
  final Widget? completed;

  @override
  State<ReorderableTasks> createState() => _ReorderableTasksState();
}

/// Distance from the top/bottom edge where dragging starts to scroll, and the
/// top speed (dp per second) right at the edge.
const _edge = 72.0;
const _maxSpeed = 1400.0;

class _ReorderableTasksState extends State<ReorderableTasks>
    with SingleTickerProviderStateMixin {
  final _stack = GlobalKey();
  final _keys = <String, GlobalKey>{};
  final _scroll = ScrollController();

  // The open tasks flattened in display order (rebuilt when [open] changes).
  late List<(TaskItemDto, bool)> _flat;
  late List<DropRow> _drop;

  Ticker? _ticker;
  Duration _last = Duration.zero;

  /// Where each pointer that is down went down. A long-press starts at the
  /// position of the pointer that made it (within the touch slop), which is
  /// how its pointer is told apart from a finger resting elsewhere.
  final _downs = <int, Offset>{};

  /// The pointer that lifted the row. Only its events move or end the drag.
  int? _primary;

  /// Index (in [_drop]) of a row that was built recently: where the search
  /// for the built rows starts.
  int _hint = 0;

  String? _active;
  bool _activeIsSub = false;
  Offset _origin = Offset.zero; // global pointer position at the lift
  Offset _pointer = Offset.zero; // latest global pointer position
  double _dx = 0, _dy = 0;
  double _slotTop = 0, _slotHeight = 0;
  MoveToDto? _target;
  double? _lineY;

  GlobalKey _keyOf(String id) => _keys.putIfAbsent(id, GlobalKey.new);

  @override
  void initState() {
    super.initState();
    _flatten();
  }

  void _flatten() {
    _flat = [
      for (final n in widget.open) ...[
        (n.task, false),
        for (final sub in n.subtasks) (sub, true),
      ],
    ];
    _drop = flatRows(widget.open);
    final ids = {for (final r in _drop) r.id};
    _keys.removeWhere((id, _) => !ids.contains(id));
  }

  @override
  void didUpdateWidget(ReorderableTasks old) {
    super.didUpdateWidget(old);
    if (!identical(old.open, widget.open)) _flatten();
    final a = _active;
    if (a != null && (!widget.enabled || !_drop.any((r) => r.id == a))) {
      _clear();
    }
  }

  @override
  void dispose() {
    _ticker?.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _clear() {
    _active = null;
    _dx = _dy = 0;
    _target = null;
    _lineY = null;
    // Stopped, not disposed: SingleTickerProviderStateMixin makes one ticker
    // for the State's life, so a disposed one cannot be made again.
    _ticker?.stop();
  }

  RenderBox? get _stackBox {
    final box = _stack.currentContext?.findRenderObject();
    return box is RenderBox && box.attached ? box : null;
  }

  /// A built row's vertical extent in the stack's coordinates; null when the
  /// row is not built.
  (double, double)? _extent(String id, RenderBox stack) {
    final box = _keys[id]?.currentContext?.findRenderObject();
    if (box is! RenderBox || !box.attached || !box.hasSize) return null;
    final top = stack.globalToLocal(box.localToGlobal(Offset.zero)).dy;
    return (top, top + box.size.height);
  }

  void _start(String id, bool isSub, Offset at) {
    if (_active != null) return; // one drag at a time
    int? lifter;
    var best = double.infinity;
    _downs.forEach((pointer, down) {
      final d = (down - at).distanceSquared;
      if (d < best) {
        best = d;
        lifter = pointer;
      }
    });
    if (lifter == null) return;
    final stack = _stackBox;
    final e = stack == null ? null : _extent(id, stack);
    if (e == null) return;
    HapticFeedback.mediumImpact();
    setState(() {
      _primary = lifter;
      _active = id;
      _activeIsSub = isSub;
      _origin = _pointer = at;
      _slotTop = e.$1;
      _slotHeight = e.$2 - e.$1;
      _dx = _dy = 0;
      _target = null;
      _lineY = null;
    });
    _hint = _drop.indexWhere((r) => r.id == id).clamp(0, _drop.length - 1);
    _syncTicker();
  }

  /// The ticker runs only while the pointer is in an edge zone.
  void _syncTicker() {
    final stack = _stackBox;
    final y = stack?.globalToLocal(_pointer).dy;
    final h = stack?.size.height;
    final inEdge =
        _active != null && y != null && (y < _edge || y > h! - _edge);
    if (inEdge) {
      if (_ticker == null || !_ticker!.isActive) {
        _last = Duration.zero;
        (_ticker ??= createTicker(_tick)).start();
      }
    } else {
      _ticker?.stop();
    }
  }

  /// The built rows around [_hint], as (index, top, bottom) in row order.
  /// Only mounted rows have a render object, so this is the screen's rows
  /// (plus the cache extent), found without scanning the whole list.
  List<(int, double, double)> _builtRows(RenderBox stack) {
    final rows = _drop;
    if (rows.isEmpty) return const [];
    var start = _hint.clamp(0, rows.length - 1);
    if (_extent(rows[start].id, stack) == null) {
      // The hint scrolled away (auto-scroll): find any built row.
      start = rows.indexWhere((r) => _extent(r.id, stack) != null);
      if (start < 0) return const [];
    }
    var lo = start, hi = start;
    while (lo > 0 && _extent(rows[lo - 1].id, stack) != null) {
      lo--;
    }
    while (hi < rows.length - 1 && _extent(rows[hi + 1].id, stack) != null) {
      hi++;
    }
    _hint = start;
    return [
      for (var i = lo; i <= hi; i++)
        (i, _extent(rows[i].id, stack)!.$1, _extent(rows[i].id, stack)!.$2),
    ];
  }

  /// Recomputes the drop from the latest pointer position and the rows that
  /// are built now.
  void _update() {
    final id = _active;
    final stack = _stackBox;
    if (id == null || stack == null) return;
    final y = stack.globalToLocal(_pointer).dy;
    final rows = _drop;
    final fromIdx = rows.indexWhere((r) => r.id == id);
    final built = _builtRows(stack);
    if (built.isEmpty) return;
    // The drop target. Only built rows have positions, and the pointer is
    // always over one of them (rows are contiguous and the pointer is inside
    // the viewport), or below the last row when it is over the card's footer
    // or the Completed card (then the last row is built). So a miss can only
    // mean "end of list" if the last row is built; otherwise the nearest
    // built row (the last one built) is used.
    String? over;
    double? lineY;
    for (final (i, top, bottom) in built) {
      final last = i == rows.length - 1;
      if (y < bottom || last && y <= bottom) {
        over = rows[i].id;
        lineY = i > fromIdx ? bottom : top;
        break;
      }
    }
    if (over == null) {
      final tail = built.last;
      final endOfList = tail.$1 == rows.length - 1;
      assert(endOfList, 'pointer below the built rows but not at the end');
      if (endOfList) {
        lineY = tail.$3; // below the last row
      } else {
        over = rows[tail.$1].id;
        lineY = tail.$1 > fromIdx ? tail.$3 : tail.$2;
      }
    }
    final delta = _pointer - _origin;
    final to = computeDrop(
      rows: rows,
      activeId: id,
      activeDepth: _activeIsSub ? 1 : 0,
      list: widget.listKey,
      overId: over,
      dx: delta.dx,
    );
    setState(() {
      _dx = delta.dx;
      _dy = delta.dy;
      _target = to;
      _lineY = to == null ? null : lineY;
    });
  }

  void _onDown(PointerDownEvent e) => _downs[e.pointer] = e.position;

  void _onMove(PointerMoveEvent e) {
    if (_active == null || e.pointer != _primary) return;
    _pointer = e.position;
    _update();
    _syncTicker();
  }

  void _onUp(PointerEvent e) {
    _downs.remove(e.pointer);
    if (e.pointer != _primary) return;
    _primary = null;
    if (e is PointerCancelEvent) {
      if (_active != null) setState(_clear);
    } else {
      _end();
    }
  }

  /// Scrolls while the pointer is within [_edge] of the top or bottom.
  void _tick(Duration elapsed) {
    final dt = (elapsed - _last).inMicroseconds / 1e6;
    _last = elapsed;
    final stack = _stackBox;
    if (_active == null || stack == null || !_scroll.hasClients) return;
    final y = stack.globalToLocal(_pointer).dy;
    final h = stack.size.height;
    final double v;
    if (y < _edge) {
      v = -((_edge - y) / _edge).clamp(0.0, 1.0);
    } else if (y > h - _edge) {
      v = ((y - (h - _edge)) / _edge).clamp(0.0, 1.0);
    } else {
      return;
    }
    final pos = _scroll.position;
    final next = (pos.pixels + v * _maxSpeed * dt).clamp(
      pos.minScrollExtent,
      pos.maxScrollExtent,
    );
    if (next == pos.pixels) return;
    pos.jumpTo(next);
    // The rows move on the next layout; then the drop is recomputed.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _active != null) _update();
    });
  }

  Future<void> _end() async {
    final id = _active, to = _target;
    if (id == null) return;
    final scope = VelvetScope.of(context);
    final messenger = ScaffoldMessenger.of(context);
    setState(_clear);
    if (to == null) return;
    await runCommand(
      scope,
      CommandDto.moveTask(id: id, to: to),
      failed: (f) => showNote(
        messenger,
        f.kind == 'invalid_input'
            ? failureSentence(f)
            : 'Couldn\'t move the task',
      ),
    );
  }

  Widget _slot(TaskItemDto t, bool isSub, Color card) {
    final lifted = _active == t.id;
    final row = TaskRow(t, isSubtask: isSub);
    Widget child = Material(
      color: card,
      // The lifted copy is drawn on top; its slot keeps the space.
      child: lifted ? Opacity(opacity: 0, child: row) : row,
    );
    if (widget.enabled) {
      child = GestureDetector(
        behavior: HitTestBehavior.translucent,
        onLongPressStart: (d) => _start(t.id, isSub, d.globalPosition),
        child: child,
      );
    }
    return KeyedSubtree(key: _keyOf(t.id), child: child);
  }

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final card = cardColor(s);
    const radius = Radius.circular(28);
    final active = _active;
    TaskItemDto? lifted;
    if (active != null) {
      for (final r in _flat) {
        if (r.$1.id == active) lifted = r.$1;
      }
    }
    final noRows = _flat.isEmpty;
    return Listener(
      onPointerDown: _onDown,
      onPointerMove: _onMove,
      onPointerUp: _onUp,
      onPointerCancel: _onUp,
      child: Stack(
        key: _stack,
        fit: StackFit.expand,
        children: [
          CustomScrollView(
            controller: _scroll,
            // A short list still takes the pull that refreshes it.
            physics: const AlwaysScrollableScrollPhysics(),
            slivers: [
              SliverPadding(
                padding: const EdgeInsets.fromLTRB(8, 12, 8, 96),
                sliver: SliverMainAxisGroup(
                  slivers: [
                    SliverToBoxAdapter(
                      child: Material(
                        color: card,
                        borderRadius: const BorderRadius.vertical(top: radius),
                        child: widget.header,
                      ),
                    ),
                    if (noRows && widget.empty != null)
                      SliverToBoxAdapter(
                        child: Material(color: card, child: widget.empty),
                      )
                    else
                      SliverList.builder(
                        itemCount: _flat.length,
                        itemBuilder: (context, i) =>
                            _slot(_flat[i].$1, _flat[i].$2, card),
                      ),
                    SliverToBoxAdapter(
                      child: Material(
                        color: card,
                        borderRadius: const BorderRadius.vertical(
                          bottom: radius,
                        ),
                        child: const SizedBox(height: 12),
                      ),
                    ),
                    if (widget.completed != null) ...[
                      const SliverToBoxAdapter(child: SizedBox(height: 8)),
                      SliverToBoxAdapter(child: widget.completed),
                    ],
                  ],
                ),
              ),
            ],
          ),
          if (lifted != null && _lineY != null)
            Positioned(
              left: 24,
              right: 24,
              top: _lineY! - 1,
              child: IgnorePointer(
                child: Container(height: 2, color: s.primary),
              ),
            ),
          if (lifted != null)
            Positioned(
              left: 8,
              right: 8,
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
                      card,
                    ),
                    clipBehavior: Clip.antiAlias,
                    child: TaskRow(lifted, isSubtask: _activeIsSub),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
