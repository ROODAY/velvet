import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/ui/home/task_row.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

void main() {
  testWidgets('long_list_builds_lazily', (tester) async {
    final mine = summary('My Tasks', open: 5000);
    final engine = FakeEngineApi()
      ..listsResult = [mine]
      ..views[mine.key] = view(
        mine,
        open: [
          for (var i = 0; i < 5000; i++)
            node(item('Task $i', id: 't$i'), [
              if (i % 50 == 0) item('Sub $i', id: 's$i'),
            ]),
        ],
      );
    await pumpPrio(tester, engine);
    expect(find.text('My Tasks'), findsWidgets);
    expect(find.text('Task 0'), findsOneWidget);
    final built = find.byType(TaskRow).evaluate().length;
    expect(built, greaterThan(3));
    expect(built, lessThan(60), reason: 'rows built: $built');
    // Scrolling reaches the far end, building rows as it goes.
    await tester.dragUntilVisible(
      find.text('Task 4999'),
      find.byType(Scrollable).last,
      const Offset(0, -4000),
      maxIteration: 2000,
    );
    expect(find.text('Task 4999'), findsOneWidget);
    expect(find.byType(TaskRow).evaluate().length, lessThan(60));
  });

  testWidgets('a_short_list_drags_in_the_same_lazy_list', (tester) async {
    final engine = _engine(3);
    await pumpPrio(tester, engine);
    // One scroll view for every size: the rows are slivers, not a Column.
    expect(find.byType(SliverList), findsOneWidget);
    await _drag(tester, find.text('Task 0'), to: find.text('Task 2'));
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't0',
        to: MoveToDto(list: _myTasks, parent: null, after: 't2'),
      ),
    );
  });

  testWidgets('long_list_still_drags', (tester) async {
    final engine = _engine(1000);
    await pumpPrio(tester, engine);
    await _drag(tester, find.text('Task 1'), to: find.text('Task 5'));
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't1',
        to: MoveToDto(list: _myTasks, parent: null, after: 't5'),
      ),
    );
  });

  testWidgets('long_list_drag_right_indents', (tester) async {
    final engine = _engine(1000);
    await pumpPrio(tester, engine);
    await _drag(tester, find.text('Task 3'), dx: 50);
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't3',
        to: MoveToDto(list: _myTasks, parent: 't2', after: null),
      ),
    );
  });

  testWidgets('drag_autoscrolls_at_edge', (tester) async {
    final engine = _engine(1000);
    await pumpPrio(tester, engine);
    final bottom =
        tester.view.physicalSize.height / tester.view.devicePixelRatio;
    final startAt = tester.getCenter(find.text('Task 1'));
    final g = await tester.startGesture(startAt);
    await tester.pump(const Duration(milliseconds: 700));
    expect(find.byKey(const ValueKey('lifted-row')), findsOneWidget);
    // To just above the bottom edge, then hold there while it scrolls.
    await g.moveTo(Offset(startAt.dx, bottom - 8));
    for (var i = 0; i < 150; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(
      find.text('Task 1'),
      findsOneWidget,
      reason: 'the list did not scroll',
    );
    await g.up();
    await tester.pumpAndSettle();
    final move = engine.commands.single as CommandDto_MoveTask;
    expect(move.id, 't1');
    final after = int.parse(move.to.after!.substring(1));
    // The first screen shows about a dozen rows; it dropped far below them.
    expect(after, greaterThan(30));
    expect(move.to.parent, isNull);
  });
}

const _myTasks = ListKeyDto.myTasks();

FakeEngineApi _engine(int n) {
  final mine = summary('My Tasks', open: n);
  return FakeEngineApi()
    ..listsResult = [mine]
    ..views[mine.key] = view(
      mine,
      open: [for (var i = 0; i < n; i++) node(item('Task $i', id: 't$i'))],
    );
}

/// Long-press [from], move to [to] (or by [dx]) in steps, release.
Future<void> _drag(
  WidgetTester tester,
  Finder from, {
  Finder? to,
  double dx = 0,
}) async {
  final start = tester.getCenter(from);
  final dest = to == null ? start + Offset(dx, 0) : tester.getCenter(to);
  final g = await tester.startGesture(start);
  await tester.pump(const Duration(milliseconds: 700));
  final step = (dest - start) / 8;
  for (var i = 0; i < 8; i++) {
    await g.moveBy(step);
    await tester.pump(const Duration(milliseconds: 16));
  }
  await g.up();
  await tester.pumpAndSettle();
}
