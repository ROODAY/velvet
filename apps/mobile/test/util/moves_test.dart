import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/util/moves.dart';

TaskItemDto _item(String id, [String? parent]) => TaskItemDto(
  id: id,
  title: id,
  details: '',
  list: const ListKeyDto.myTasks(),
  parent: parent,
  overdue: false,
  starred: false,
  tags: const [],
  completed: false,
);
TaskNodeDto _node(String id, [List<String> subs = const []]) => TaskNodeDto(
  task: _item(id),
  subtasks: [for (final s in subs) _item(s, id)],
  openSubtasks: subs.length,
  hasSubtasks: subs.isNotEmpty,
);

MoveToDto _mt(String? parent, String? after) =>
    MoveToDto(list: const ListKeyDto.myTasks(), parent: parent, after: after);

void main() {
  final open = [
    _node('a'),
    _node('b', ['b1', 'b2']),
    _node('c'),
    _node('d'),
  ];

  group('keyMove', () {
    test('moves top-level tasks past whole families', () {
      expect(keyMove(open, 'c', MoveAction.up), _mt(null, 'a'));
      expect(keyMove(open, 'b', MoveAction.up), _mt(null, null));
      expect(keyMove(open, 'b', MoveAction.down), _mt(null, 'c'));
      expect(keyMove(open, 'a', MoveAction.up), isNull);
      expect(keyMove(open, 'd', MoveAction.down), isNull);
    });
    test('moves to the top and bottom among siblings', () {
      expect(keyMove(open, 'c', MoveAction.top), _mt(null, null));
      expect(keyMove(open, 'a', MoveAction.bottom), _mt(null, 'd'));
      expect(keyMove(open, 'a', MoveAction.top), isNull);
      expect(keyMove(open, 'd', MoveAction.bottom), isNull);
    });
    test('moves subtasks within their parent', () {
      expect(keyMove(open, 'b2', MoveAction.up), _mt('b', null));
      expect(keyMove(open, 'b1', MoveAction.down), _mt('b', 'b2'));
      expect(keyMove(open, 'b1', MoveAction.up), isNull);
      expect(keyMove(open, 'b2', MoveAction.bottom), isNull);
    });
    test('indents under the task above, after its last subtask', () {
      expect(keyMove(open, 'c', MoveAction.indent), _mt('b', 'b2'));
      expect(keyMove(open, 'b', MoveAction.indent), _mt('a', null));
      expect(keyMove(open, 'a', MoveAction.indent), isNull);
      expect(keyMove(open, 'b1', MoveAction.indent), isNull);
    });
    test('unindents a subtask below its parent', () {
      expect(keyMove(open, 'b1', MoveAction.unindent), _mt(null, 'b'));
      expect(keyMove(open, 'c', MoveAction.unindent), isNull);
    });
    test('ignores unknown ids', () {
      expect(keyMove(open, 'zz', MoveAction.up), isNull);
    });
  });

  // Ports of apps/web/src/dnd/drop.test.ts. The indent step is the app's 34dp
  // (web: 32px), so the web's `dx: 32` case uses 34.
  group('computeDrop within a list', () {
    const rows = [
      DropRow('a', 0, null),
      DropRow('b', 0, null),
      DropRow('b1', 1, 'b'),
      DropRow('c', 0, null),
      DropRow('d', 0, null),
    ];
    MoveToDto? drop(String active, String? over, {double dx = 0}) =>
        computeDrop(
          rows: rows,
          activeId: active,
          activeDepth: rows.firstWhere((r) => r.id == active).depth,
          list: const ListKeyDto.myTasks(),
          overId: over,
          dx: dx,
        );

    test('lands below the row it is dragged down onto', () {
      expect(drop('a', 'd'), _mt(null, 'd'));
    });
    test('lands above the row it is dragged up onto', () {
      expect(drop('d', 'a'), _mt(null, null));
      expect(drop('d', 'c'), _mt(null, 'b'));
    });
    test('a drop below a subtask at depth 0 goes after its parent', () {
      expect(drop('a', 'b1'), _mt(null, 'b'));
    });
    test('is null when nothing changes', () {
      expect(drop('c', 'c'), isNull);
      expect(drop('b1', 'b1'), isNull);
    });
    test('dragging right indents under the row above, left outdents', () {
      expect(drop('c', 'c', dx: 40), _mt('b', 'b1'));
      expect(drop('d', 'd', dx: 34), _mt('c', null));
      expect(drop('b1', 'b1', dx: -40), _mt(null, 'b'));
      expect(drop('b1', 'b1', dx: -10), isNull);
    });
    test('cannot indent the first row', () {
      expect(drop('a', 'a', dx: 60), isNull);
    });
    test('the subtasks of a dragged task travel with it', () {
      expect(drop('b', 'd'), _mt(null, 'd'));
      expect(drop('b', 'c'), _mt(null, 'c'));
    });
    test('null over means the end', () {
      expect(drop('a', null), _mt(null, 'd'));
    });
  });
}
