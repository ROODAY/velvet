import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/ui/home/task_row.dart';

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
    await pumpVelvet(tester, engine);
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

  testWidgets('long_search_results_build_lazily', (tester) async {
    final mine = summary('My Tasks', open: 2000);
    final engine = _engine(1)
      ..searchResult = SearchResultDto(
        groups: [
          SearchGroupDto(
            list: mine,
            count: 2000,
            open: [
              for (var i = 0; i < 2000; i++)
                SearchHitDto(
                  task: item('Match $i', id: 'm$i'),
                  hasSubtasks: false,
                  openSubtasks: 0,
                ),
            ],
            completed: const [],
          ),
        ],
        moreInCompleted: false,
        moreInDetails: false,
      );
    await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('Search'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Priority'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('No priority'));
    await tester.pumpAndSettle();
    expect(find.byType(TaskRow).evaluate().length, lessThan(60));
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await tester.dragUntilVisible(
      find.text('Match 1999'),
      find.byType(CustomScrollView).last,
      const Offset(0, -4000),
      maxIteration: 2000,
    );
    expect(find.text('Match 1999'), findsOneWidget);
  });

  testWidgets('a_short_list_drags_in_the_same_lazy_list', (tester) async {
    final engine = _engine(3);
    await pumpVelvet(tester, engine);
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
    await pumpVelvet(tester, engine);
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
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Task 3'), dx: 50);
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't3',
        to: MoveToDto(list: _myTasks, parent: 't2', after: null),
      ),
    );
  });

  testWidgets('tall_row_large_text_scale_drops_correctly', (tester) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2.0;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    final engine = _engine(1000);
    await pumpVelvet(tester, engine);
    final h = tester.getSize(find.byType(TaskRow).first).height;
    expect(h, greaterThan(64), reason: 'rows should be tall at 2.0 scale');
    await _drag(tester, find.text('Task 0'), to: find.text('Task 2'));
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't0',
        to: MoveToDto(list: _myTasks, parent: null, after: 't2'),
      ),
    );
  });

  testWidgets('second_finger_does_not_move_or_end_drag', (tester) async {
    final engine = _engine(1000);
    await pumpVelvet(tester, engine);
    final from = tester.getCenter(find.text('Task 1'));
    final to = tester.getCenter(find.text('Task 5'));
    final other = tester.getCenter(find.text('Task 8'));
    final g1 = await tester.startGesture(from, pointer: 1);
    await tester.pump(const Duration(milliseconds: 700));
    expect(find.byKey(const ValueKey('lifted-row')), findsOneWidget);
    // A second finger touches, wiggles a little and lifts.
    final g2 = await tester.startGesture(other, pointer: 2);
    await g2.moveBy(const Offset(4, 4));
    await tester.pump(const Duration(milliseconds: 16));
    await g2.up();
    await tester.pump(const Duration(milliseconds: 16));
    expect(engine.commands, isEmpty);
    expect(find.byKey(const ValueKey('lifted-row')), findsOneWidget);
    // Finger 1 finishes the drag.
    for (var i = 1; i <= 8; i++) {
      await g1.moveTo(from + (to - from) * (i / 8));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await g1.up();
    await tester.pumpAndSettle();
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't1',
        to: MoveToDto(list: _myTasks, parent: null, after: 't5'),
      ),
    );
  });

  testWidgets('resting_finger_then_long_press_with_another_finger_drags', (
    tester,
  ) async {
    final engine = _engine(1000);
    await pumpVelvet(tester, engine);
    final from = tester.getCenter(find.text('Task 1'));
    final to = tester.getCenter(find.text('Task 5'));
    // Finger A rests on the card's header (no row under it), staying down.
    final a = await tester.startGesture(
      tester.getCenter(find.byTooltip('Change sort order')) -
          const Offset(80, 0),
      pointer: 1,
    );
    await tester.pump(const Duration(milliseconds: 100));
    // Finger B long-presses Task 1 and drags it.
    final b = await tester.startGesture(from, pointer: 2);
    await tester.pump(const Duration(milliseconds: 700));
    expect(find.byKey(const ValueKey('lifted-row')), findsOneWidget);
    for (var i = 1; i <= 8; i++) {
      await b.moveTo(from + (to - from) * (i / 8));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await b.up();
    await tester.pumpAndSettle();
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 't1',
        to: MoveToDto(list: _myTasks, parent: null, after: 't5'),
      ),
    );
    await a.up();
    await tester.pumpAndSettle();
    expect(engine.commands, hasLength(1));
  });

  testWidgets('two_edge_drags_in_a_row_both_autoscroll', (tester) async {
    final engine = _engine(1000);
    await pumpVelvet(tester, engine);
    final bottom =
        tester.view.physicalSize.height / tester.view.devicePixelRatio;

    Future<void> edgeDrag(Finder row) async {
      final startAt = tester.getCenter(row);
      final g = await tester.startGesture(startAt);
      await tester.pump(const Duration(milliseconds: 700));
      expect(find.byKey(const ValueKey('lifted-row')), findsOneWidget);
      await g.moveTo(Offset(startAt.dx, bottom - 8));
      for (var i = 0; i < 40; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
      await g.up();
      await tester.pumpAndSettle();
    }

    await edgeDrag(find.text('Task 1'));
    // The list is far down now: take the first row on screen.
    final onScreen = find.textContaining('Task ').hitTestable();
    await edgeDrag(onScreen.at(3));
    // The second drag's ticker would have thrown (a disposed ticker made
    // again by the single-ticker mixin).
    expect(tester.takeException(), isNull);
    expect(engine.commands, hasLength(2));
  });

  testWidgets('drag_autoscrolls_at_edge', (tester) async {
    final engine = _engine(1000);
    await pumpVelvet(tester, engine);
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
