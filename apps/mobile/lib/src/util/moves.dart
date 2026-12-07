import '../rust/api/types.dart';

/// Ports of `apps/web/src/lib/moves.ts` and `apps/web/src/dnd/drop.ts`: they
/// only map a gesture to a [MoveToDto]. No order keys, no legality: the core
/// computes positions and refuses illegal moves (repeating tasks, ...).

enum MoveAction { up, down, top, bottom, indent, unindent }

/// Move to the top of the task's siblings.
MoveToDto topOf(TaskItemDto item) =>
    MoveToDto(list: item.list, parent: item.parent, after: null);

/// A subtask becomes a task, right below its former parent.
MoveToDto unindentOf(TaskItemDto item) =>
    MoveToDto(list: item.list, parent: null, after: item.parent);

/// Where a keyboard-style move sends task [id], from the card's open tasks in
/// display order; null when it would not move.
MoveToDto? keyMove(List<TaskNodeDto> open, String id, MoveAction action) {
  final top = open.indexWhere((n) => n.task.id == id);
  final parentNode = top >= 0
      ? null
      : open.where((n) => n.subtasks.any((s) => s.id == id)).firstOrNull;
  final siblings = top >= 0
      ? [for (final n in open) n.task]
      : (parentNode?.subtasks ?? const <TaskItemDto>[]);
  final at = siblings.indexWhere((s) => s.id == id);
  if (at < 0) return null;
  final item = siblings[at];
  MoveToDto to(String? after) =>
      MoveToDto(list: item.list, parent: item.parent, after: after);
  String? idAt(int i) => i >= 0 && i < siblings.length ? siblings[i].id : null;
  switch (action) {
    case MoveAction.up:
      return at == 0 ? null : to(idAt(at - 2));
    case MoveAction.down:
      return at == siblings.length - 1 ? null : to(siblings[at + 1].id);
    case MoveAction.top:
      return at == 0 ? null : to(null);
    case MoveAction.bottom:
      return at == siblings.length - 1 ? null : to(siblings.last.id);
    case MoveAction.unindent:
      return item.parent == null ? null : unindentOf(item);
    case MoveAction.indent:
      if (item.parent != null || top <= 0) return null;
      final above = open[top - 1];
      return MoveToDto(
        list: item.list,
        parent: above.task.id,
        after: above.subtasks.lastOrNull?.id,
      );
  }
}

/// A list's open rows flattened in display order.
class DropRow {
  const DropRow(this.id, this.depth, this.parent);
  final String id;
  final int depth; // 0 or 1
  final String? parent;
}

List<DropRow> flatRows(List<TaskNodeDto> open) => [
  for (final n in open) ...[
    DropRow(n.task.id, 0, null),
    for (final s in n.subtasks) DropRow(s.id, 1, n.task.id),
  ],
];

/// Horizontal drag distance that changes the depth, in dp: one indent step.
const indentPx = 34.0;

/// Where a drop lands: below the row that ends up above the dragged one, at
/// the depth the horizontal offset asks for (the dragged task's own depth when
/// the offset is small). Null when nothing changes. [overId] null means below
/// the last row.
MoveToDto? computeDrop({
  required List<DropRow> rows,
  required String activeId,
  required int activeDepth,
  required ListKeyDto list,
  required String? overId,
  bool sameCard = true,
  bool below = false,
  required double dx,
}) {
  // The dragged task's subtasks travel with it.
  final items = rows.where((r) => r.parent != activeId).toList();
  final rest = items.where((r) => r.id != activeId).toList();
  DropRow? above;
  if (sameCard) {
    final from = items.indexWhere((r) => r.id == activeId);
    if (from < 0) return null;
    final over = overId == null
        ? items.length - 1
        : items.indexWhere((r) => r.id == overId);
    if (over < 0) return null;
    final moved = [...items];
    moved.insert(over, moved.removeAt(from));
    above = over - 1 >= 0 ? moved[over - 1] : null;
  } else {
    var at = rest.length;
    if (overId != null) {
      final over = rest.indexWhere((r) => r.id == overId);
      if (over < 0) return null;
      at = below ? over + 1 : over;
    }
    above = at - 1 >= 0 ? rest[at - 1] : null;
  }

  var depth = dx >= indentPx
      ? 1
      : dx <= -indentPx
      ? 0
      : activeDepth;
  if (above == null) depth = 0;
  final MoveToDto to;
  if (depth == 1 && above != null) {
    to = above.depth == 0
        ? MoveToDto(list: list, parent: above.id, after: null)
        : MoveToDto(list: list, parent: above.parent, after: above.id);
  } else {
    to = MoveToDto(
      list: list,
      parent: null,
      after: above == null ? null : (above.parent ?? above.id),
    );
  }

  if (sameCard) {
    final mine = rows.where((r) => r.id == activeId).firstOrNull;
    if (mine != null) {
      final prior = rows.where((r) => r.parent == mine.parent).toList();
      final idx = prior.indexWhere((r) => r.id == activeId);
      final currentAfter = idx > 0 ? prior[idx - 1].id : null;
      if (to.parent == mine.parent && to.after == currentAfter) return null;
    }
  }
  return to;
}
