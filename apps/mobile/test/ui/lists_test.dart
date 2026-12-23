import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

const _errandsKey = ListKeyDto.named('Errands');
const _myTasks = ListKeyDto.myTasks();

TaskItemDto _sub(String title, String id, String parent) => TaskItemDto(
  id: id,
  title: title,
  details: '',
  list: _myTasks,
  parent: parent,
  overdue: false,
  starred: false,
  tags: const [],
  completed: false,
);

/// My Tasks: Buy milk (a, subtask Oat a1), Call mum (b), Water plants (c).
/// Errands: Post parcel (p).
FakeEngineApi _setup({SortModeDto sort = SortModeDto.myOrder}) {
  ListSummaryDto s(ListSummaryDto l) => ListSummaryDto(
    key: l.key,
    name: l.name,
    sort: sort,
    openCount: l.openCount,
  );
  final mine = s(summary('My Tasks', open: 3));
  final errands = s(summary('Errands', open: 1));
  return FakeEngineApi()
    ..listsResult = [mine, errands]
    ..views[mine.key] = view(
      mine,
      open: [
        node(item('Buy milk', id: 'a'), [_sub('Oat', 'a1', 'a')]),
        node(item('Call mum', id: 'b')),
        node(item('Water plants', id: 'c')),
      ],
    )
    ..views[errands.key] = view(
      errands,
      open: [node(item('Post parcel', id: 'p', list: errands.key))],
    );
}

/// Long-press [from], move it to [to] in steps (plus [dx]), release.
Future<void> _drag(
  WidgetTester tester,
  Finder from, {
  Finder? to,
  double dy = 0,
  double dx = 0,
}) async {
  final start = tester.getCenter(from);
  final dest = to == null ? start + Offset(dx, dy) : tester.getCenter(to);
  final g = await tester.startGesture(start);
  await tester.pump(const Duration(milliseconds: 700));
  final step = (dest - start + Offset(to == null ? 0 : dx, 0)) / 8;
  for (var i = 0; i < 8; i++) {
    await g.moveBy(step);
    await tester.pump(const Duration(milliseconds: 16));
  }
  await g.up();
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('drag_disabled_outside_my_order', (tester) async {
    final engine = _setup(sort: SortModeDto.title);
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Call mum'), dy: -150);
    expect(find.byKey(const ValueKey('lifted-row')), findsNothing);
    expect(engine.commands, isEmpty);
  });

  testWidgets('drag_reorders_sends_move_task_after', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Call mum'), to: find.text('Water plants'));
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 'b',
        to: MoveToDto(list: _myTasks, parent: null, after: 'c'),
      ),
    );
  });

  testWidgets('drag_up_to_top_moves_first', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Call mum'), dy: -150);
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 'b',
        to: MoveToDto(list: _myTasks, parent: null, after: null),
      ),
    );
  });

  testWidgets('long_press_lifts_the_row', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    final g = await tester.startGesture(
      tester.getCenter(find.text('Call mum')),
    );
    await tester.pump(const Duration(milliseconds: 700));
    expect(find.byKey(const ValueKey('lifted-row')), findsOneWidget);
    await g.up();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('lifted-row')), findsNothing);
    expect(engine.commands, isEmpty);
  });

  testWidgets('drag_right_indents', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Call mum'), dx: 50);
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 'b',
        to: MoveToDto(list: _myTasks, parent: 'a', after: 'a1'),
      ),
    );
  });

  testWidgets('drag_a_subtask_left_outdents_it', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Oat'), dx: -50);
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 'a1',
        to: MoveToDto(list: _myTasks, parent: null, after: 'a'),
      ),
    );
  });

  testWidgets('drag_a_parent_sends_one_move_and_subtasks_stay_with_it', (
    tester,
  ) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await _drag(tester, find.text('Buy milk'), to: find.text('Call mum'));
    expect(
      engine.commands.single,
      const CommandDto.moveTask(
        id: 'a',
        to: MoveToDto(list: _myTasks, parent: null, after: 'b'),
      ),
    );
  });

  testWidgets('plain_fling_still_switches_tabs', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await tester.drag(find.text('Call mum'), const Offset(-600, 0));
    await tester.pumpAndSettle();
    expect(find.text('Post parcel'), findsOneWidget);
    expect(engine.commands, isEmpty);
  });

  testWidgets('indent_refusal_shows_snackbar', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    engine.failNext = const VelvetException(
      'invalid_input',
      'a repeating task can\'t have subtasks',
    );
    await _drag(tester, find.text('Call mum'), dx: 50);
    expect(find.text('A repeating task can\'t have subtasks.'), findsOneWidget);
  });

  testWidgets('rename_list_works_in_landscape', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Rename list'));
    await tester.pumpAndSettle();
    // A phone on its side, the keyboard open.
    tester.view.devicePixelRatio = 3;
    tester.view.physicalSize = const Size(800, 360) * 3;
    tester.view.viewInsets = const FakeViewPadding(bottom: 200 * 3);
    addTearDown(tester.view.reset);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Rename').hitTestable(), findsOneWidget);
    expect(find.byType(TextField).hitTestable(), findsOneWidget);
    // Still in the field, or the keyboard would close.
    expect(tester.testTextInput.isVisible, isTrue);
    await tester.tap(find.text('Cancel').hitTestable());
  });

  testWidgets('rename_list_duplicate_shows_error', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await tester.tap(find.text('Errands').first);
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Rename list'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Errands').last,
      'Chores',
    );
    engine.failNext = const VelvetException('duplicate_list_name', 'dup');
    await tester.tap(find.text('Rename'));
    await tester.pumpAndSettle();
    expect(find.text('A list with this name already exists'), findsOneWidget);
    await tester.tap(find.text('Rename'));
    await tester.pumpAndSettle();
    expect(
      engine.commands.last,
      const CommandDto.renameList(list: _errandsKey, name: 'Chores'),
    );
    expect(find.text('Rename list'), findsNothing);
  });

  testWidgets('delete_list_confirms_and_my_tasks_cannot_be_deleted', (
    tester,
  ) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    // The default list: the entry is disabled with its explanation.
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    expect(find.text('Default list can\'t be deleted'), findsOneWidget);
    await tester.tap(find.text('Delete list'));
    await tester.pumpAndSettle();
    expect(find.text('Delete this list?'), findsNothing);
    await tester.tapAt(const Offset(10, 10));
    await tester.pumpAndSettle();
    expect(engine.commands, isEmpty);
    // Another list: confirm first; Cancel sends nothing, Delete sends it.
    await tester.tap(find.text('Errands').first);
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete list'));
    await tester.pumpAndSettle();
    expect(find.text('Delete this list?'), findsOneWidget);
    expect(
      find.text('All tasks in this list will be permanently deleted'),
      findsOneWidget,
    );
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(engine.commands, isEmpty);
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete list'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(TextButton, 'Delete'));
    await tester.pumpAndSettle();
    expect(
      engine.commands.single,
      const CommandDto.deleteList(list: _errandsKey),
    );
  });

  testWidgets('sort_menu_sets_sort', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('Change sort order'));
    await tester.pumpAndSettle();
    expect(find.text('Sort by'), findsOneWidget);
    expect(find.byType(Radio<SortModeDto>), findsNothing);
    expect(find.byIcon(Icons.check), findsOneWidget);
    final handle = tester.ensureSemantics();
    expect(
      tester.getSemantics(find.widgetWithText(InkWell, 'My order')),
      matchesSemantics(
        isButton: true,
        isSelected: true,
        hasSelectedState: true,
        hasTapAction: true,
        hasFocusAction: true,
        isFocusable: true,
        label: 'My order',
      ),
    );
    expect(
      tester
          .getSemantics(find.widgetWithText(InkWell, 'Title'))
          .flagsCollection
          .isSelected
          .toString(),
      isNot(contains('true')),
    );
    handle.dispose();
    for (final l in [
      'My order',
      'Date',
      'Deadline',
      'Starred recently',
      'Title',
    ]) {
      expect(find.text(l), findsOneWidget);
    }
    await tester.tap(find.text('Title'));
    await tester.pumpAndSettle();
    expect(
      engine.commands.single,
      const CommandDto.setListSort(list: _myTasks, sort: SortModeDto.title),
    );
  });

  testWidgets('delete_all_completed_confirms', (tester) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('More options'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete all completed tasks'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(
      engine.commands.single,
      const CommandDto.deleteCompleted(list: _myTasks),
    );
    // Google Tasks confirms with an Undo snackbar, not a dialog.
    expect(find.text('Completed tasks deleted'), findsOneWidget);
    expect(find.text('Undo'), findsOneWidget);
    await tester.pumpAndSettle(const Duration(seconds: 5));
  });

  testWidgets('tab_long_press_opens_reorder_sheet_and_sends_move_list', (
    tester,
  ) async {
    final engine = _setup();
    await pumpVelvet(tester, engine);
    // Starred and "New list" do not open it.
    await tester.longPress(find.byIcon(Icons.star).first);
    await tester.pumpAndSettle();
    expect(find.text('Reorder lists'), findsNothing);
    await tester.longPress(find.text('Errands').first);
    await tester.pumpAndSettle();
    expect(find.text('Reorder lists'), findsOneWidget);
    expect(find.byIcon(Icons.drag_indicator), findsNWidgets(2));
    expect(find.byTooltip('Open list'), findsNWidgets(2));

    // Drag Errands' handle above My Tasks.
    final g = await tester.startGesture(
      tester.getCenter(find.byIcon(Icons.drag_indicator).last),
    );
    await tester.pump(const Duration(milliseconds: 100));
    for (var i = 0; i < 6; i++) {
      await g.moveBy(const Offset(0, -20));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await g.up();
    await tester.pumpAndSettle();
    expect(
      engine.commands.single,
      const CommandDto.moveList(list: _errandsKey, toIndex: 0),
    );

    // "Open list" selects that tab and closes the sheet.
    await tester.tap(find.byTooltip('Open list').last);
    await tester.pumpAndSettle();
    expect(find.text('Reorder lists'), findsNothing);
    // The fake keeps its scripted order, so the last row is still Errands.
    expect(find.text('Post parcel'), findsOneWidget);
  });

  group('headings', () {
    const key = _myTasks;
    ListSummaryDto dated(SortModeDto sort) =>
        ListSummaryDto(key: key, name: 'My Tasks', sort: sort, openCount: 4);

    testWidgets('date sort shows headings', (tester) async {
      final s = dated(SortModeDto.date);
      final engine = FakeEngineApi()
        ..listsResult = [s]
        ..views[key] = view(
          s,
          open: [
            node(item('Old', id: 'o'), const [], const HeadingDto.past()),
            node(item('Now', id: 'n'), const [], const HeadingDto.today()),
            node(item('Soon', id: 's'), const [], const HeadingDto.tomorrow()),
            node(item('Never', id: 'z'), const [], const HeadingDto.noDate()),
          ],
        );
      await pumpVelvet(tester, engine);
      double y(String t) => tester.getTopLeft(find.text(t)).dy;
      for (final h in ['Past', 'Today', 'Tomorrow', 'No date']) {
        expect(find.text(h), findsOneWidget);
      }
      expect(y('Past'), lessThan(y('Old')));
      expect(y('Old'), lessThan(y('Today')));
      expect(y('Today'), lessThan(y('Now')));
      expect(y('Now'), lessThan(y('Tomorrow')));
      expect(y('Tomorrow'), lessThan(y('Soon')));
      expect(y('Soon'), lessThan(y('No date')));
      expect(y('No date'), lessThan(y('Never')));
    });

    testWidgets('my order shows none', (tester) async {
      final engine = _setup();
      await pumpVelvet(tester, engine);
      for (final h in ['Past', 'Today', 'Tomorrow', 'No date']) {
        expect(find.text(h), findsNothing);
      }
    });

    testWidgets('headings follow the day change', (tester) async {
      final s = dated(SortModeDto.date);
      final engine = FakeEngineApi()
        ..listsResult = [s]
        ..views[key] = view(
          s,
          open: [
            node(item('A', id: 'a'), const [], const HeadingDto.today()),
            node(item('B', id: 'b'), const [], const HeadingDto.tomorrow()),
          ],
        );
      final app = await pumpVelvet(tester, engine);
      double y(String t) => tester.getTopLeft(find.text(t)).dy;
      expect(y('Tomorrow'), lessThan(y('B')));
      expect(y('Tomorrow'), greaterThan(y('Today')));

      // Past midnight the engine regroups: B is now today, A is past.
      app.clock.set(app.clock.now().add(const Duration(days: 1)));
      engine.views[key] = view(
        s,
        open: [
          node(item('A', id: 'a'), const [], const HeadingDto.past()),
          node(item('B', id: 'b'), const [], const HeadingDto.today()),
        ],
      );
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(find.text('Tomorrow'), findsNothing);
      expect(y('Past'), lessThan(y('A')));
      expect(y('Today'), greaterThan(y('A')));
      expect(y('Today'), lessThan(y('B')));
    });
  });
}
