import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

final _mine = summary('My Tasks', open: 2);
final _errands = summary('Errands', open: 1);

FakeEngineApi _engine() => FakeEngineApi()
  ..listsResult = [_mine, _errands]
  ..views[_mine.key] = view(_mine, open: [node(item('Buy milk', id: 'a'))])
  ..views[_errands.key] = view(_errands);

const _none = SearchResultDto(
  groups: [],
  moreInCompleted: false,
  moreInDetails: false,
);

SearchResultDto _found() => SearchResultDto(
  groups: [
    SearchGroupDto(
      list: _mine,
      count: 2,
      open: [
        const SearchHitDto(task: _milk, hasSubtasks: false, openSubtasks: 0),
        SearchHitDto(
          task: item('Oat milk', id: 'oat'),
          parentTitle: 'Groceries',
          hasSubtasks: false,
          openSubtasks: 0,
        ),
      ],
      completed: const [],
    ),
    SearchGroupDto(
      list: _errands,
      count: 1,
      open: const [],
      completed: [
        SearchHitDto(
          task: item(
            'Milk the goat',
            id: 'goat',
            list: _errands.key,
            completed: true,
          ),
          hasSubtasks: false,
          openSubtasks: 0,
        ),
      ],
    ),
  ],
  moreInCompleted: false,
  moreInDetails: false,
);

const _milk = TaskItemDto(
  id: 'milk',
  title: 'Milk run',
  details: '',
  list: ListKeyDto.myTasks(),
  overdue: false,
  starred: false,
  tags: [],
  completed: false,
);

/// A phone's screen, so the result cards are all built.
void _phone(WidgetTester tester) {
  tester.view.physicalSize = const Size(412, 915) * 3;
  tester.view.devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

Future<FakeEngineApi> _open(WidgetTester tester, [FakeEngineApi? e]) async {
  final engine = e ?? _engine();
  _phone(tester);
  await pumpVelvet(tester, engine);
  await tester.tap(find.byTooltip('Search'));
  await tester.pumpAndSettle();
  return engine;
}

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(find.byType(TextField), text);
  await tester.pump(const Duration(milliseconds: 150));
  await tester.pumpAndSettle();
}

Future<void> _choose(WidgetTester tester, String chip, String option) async {
  await tester.tap(find.byTooltip(chip));
  await tester.pumpAndSettle();
  await tester.tap(find.text(option).last);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('the last result scrolls clear of the navigation bar', (
    tester,
  ) async {
    final many = SearchResultDto(
      groups: [
        SearchGroupDto(
          list: _mine,
          count: 40,
          open: [
            for (var i = 0; i < 40; i++)
              SearchHitDto(
                task: item('Milk $i', id: 'm$i'),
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
    final engine = _engine()..searchResult = many;
    _phone(tester);
    tester.view.padding = const FakeViewPadding(bottom: 48 * 3);
    tester.view.viewPadding = const FakeViewPadding(bottom: 48 * 3);
    await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('Search'));
    await tester.pumpAndSettle();
    await _type(tester, 'milk');
    await tester.fling(
      find.byType(CustomScrollView).last,
      const Offset(0, -9000),
      9000,
    );
    await tester.pumpAndSettle();
    final bottom = tester.getRect(find.text('Milk 39')).bottom;
    // The card's end, then a gap as large as without a navigation bar.
    expect(bottom, lessThan(915 - 48 - 24));
  });

  testWidgets('an empty field shows nothing and asks nothing', (tester) async {
    final engine = await _open(tester);
    expect(find.text('Search tasks'), findsOneWidget);
    expect(engine.queries, isEmpty);
    expect(find.text('No tasks match'), findsNothing);
    // Spaces only are still empty.
    await _type(tester, '   ');
    expect(engine.queries, isEmpty);
  });

  testWidgets('waits 150 ms after typing, then shows the groups', (
    tester,
  ) async {
    final engine = _engine()..searchResult = _found();
    await _open(tester, engine);
    await tester.enterText(find.byType(TextField), 'mil');
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byType(TextField), 'milk');
    await tester.pump(const Duration(milliseconds: 149));
    expect(engine.queries, isEmpty);
    await tester.pump(const Duration(milliseconds: 1));
    await tester.pumpAndSettle();
    expect(engine.queries, hasLength(1));
    final q = engine.queries.single;
    expect(q.text, 'milk');
    expect(q.status, SearchStatusDto.open);
    expect(q.fields, SearchInDto.title);
    expect(q.lists, isNull);

    // Grouped by list, each headed by its name and count.
    for (final (name, count) in [('My Tasks', '2'), ('Errands', '1')]) {
      final heading = find.ancestor(
        of: find.text(name),
        matching: find.byType(Row),
      );
      expect(
        find.descendant(of: heading.first, matching: find.text(count)),
        findsOneWidget,
      );
    }
    expect(
      tester.getTopLeft(find.text('My Tasks')).dy,
      lessThan(tester.getTopLeft(find.text('Errands')).dy),
    );
    expect(find.text('Milk run'), findsOneWidget);
    // A subtask shows its parent's title above it.
    expect(find.text('Groceries'), findsOneWidget);
    expect(
      tester.getTopLeft(find.text('Groceries')).dy,
      lessThan(tester.getTopLeft(find.text('Oat milk')).dy),
    );
    // A completed match shows as completed.
    expect(find.text('Milk the goat'), findsOneWidget);
    expect(find.byIcon(Icons.check), findsOneWidget);
  });

  testWidgets('rows complete, star and open the editor', (tester) async {
    final engine = _engine()
      ..searchResult = _found()
      ..tasks['milk'] = _milk;
    await _open(tester, engine);
    await _type(tester, 'milk');
    await tester.tap(find.byIcon(Icons.radio_button_unchecked).first);
    await tester.pumpAndSettle();
    expect(engine.commands, contains(const CommandDto.complete(id: 'milk')));
    expect(find.text('Task completed'), findsOneWidget);
    await tester.tap(find.byTooltip('Not starred').first);
    await tester.pumpAndSettle();
    expect(engine.commands.last, isA<CommandDto_UpdateTask>());
    await tester.tap(find.text('Milk run'));
    await tester.pumpAndSettle();
    expect(find.byType(TextField), findsWidgets);
    expect(engine.calls, contains('task:milk'));
  });

  testWidgets('results follow an engine change', (tester) async {
    final engine = _engine()..searchResult = _found();
    final app = await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('Search'));
    await tester.pumpAndSettle();
    await _type(tester, 'milk');
    expect(find.text('Milk run'), findsOneWidget);
    engine.searchResult = _none;
    app.views.refresh();
    await tester.pumpAndSettle();
    expect(find.text('Milk run'), findsNothing);
    expect(find.text('No tasks match'), findsOneWidget);
  });

  testWidgets('the filters change the query', (tester) async {
    final engine = await _open(tester);
    await _type(tester, 'milk');
    expect(find.text('Open'), findsOneWidget);
    expect(find.text('Title'), findsOneWidget);
    expect(find.text('All lists'), findsOneWidget);

    await _choose(tester, 'Status', 'Both');
    expect(engine.queries.last.status, SearchStatusDto.both);
    expect(find.text('Both'), findsOneWidget);

    await _choose(tester, 'Search in', 'Title and details');
    expect(engine.queries.last.fields, SearchInDto.titleAndDetails);

    await tester.tap(find.byTooltip('Lists'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(CheckboxListTile, 'Errands'));
    await tester.pumpAndSettle();
    expect(engine.queries.last.lists, [_errands.key]);
    await tester.tap(find.widgetWithText(CheckboxListTile, 'My Tasks'));
    await tester.pumpAndSettle();
    // Every list chosen is all lists.
    expect(engine.queries.last.lists, isNull);
    // From all lists, a tap picks that one list.
    await tester.tap(find.widgetWithText(CheckboxListTile, 'Errands'));
    await tester.pumpAndSettle();
    expect(engine.queries.last.lists, [_errands.key]);
    await tester.tapAt(const Offset(10, 10));
    await tester.pumpAndSettle();
    // One list chosen: the chip names it.
    expect(
      find.descendant(
        of: find.byType(FilterChip),
        matching: find.text('Errands'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('no match offers the filters that would find more', (
    tester,
  ) async {
    final engine = _engine()
      ..searchAnswer = (q) => SearchResultDto(
        groups: const [],
        moreInCompleted: q.status == SearchStatusDto.open,
        moreInDetails: q.fields == SearchInDto.title,
      );
    await _open(tester, engine);
    await _type(tester, 'dentist');
    expect(find.text('No tasks match'), findsOneWidget);
    expect(find.text('Search completed tasks too'), findsOneWidget);
    expect(find.text('Search details too'), findsOneWidget);
    await tester.tap(find.text('Search completed tasks too'));
    await tester.pumpAndSettle();
    expect(engine.queries.last.status, SearchStatusDto.both);
    expect(find.text('Search completed tasks too'), findsNothing);
    await tester.tap(find.text('Search details too'));
    await tester.pumpAndSettle();
    expect(engine.queries.last.fields, SearchInDto.titleAndDetails);
    expect(find.text('Search details too'), findsNothing);
  });

  testWidgets("the last row's highlight keeps in the card's corners", (
    tester,
  ) async {
    await _open(tester, _engine()..searchResult = _found());
    await _type(tester, 'milk');
    // Where the ink of the row with [title] shows, from the card's edges.
    (Path, Size) ink(String title) {
      final material = find
          .ancestor(of: find.text(title), matching: find.byType(Material))
          .first;
      final clip = tester.widget<ClipPath>(
        find.descendant(of: material, matching: find.byType(ClipPath)).first,
      );
      final size = tester.getSize(material);
      return (
        clip.clipBehavior == Clip.none
            ? (Path()..addRect(Offset.zero & size))
            : clip.clipper!.getClip(size),
        size,
      );
    }

    final (last, size) = ink('Oat milk');
    expect(last.contains(const Offset(1, 1)), isTrue);
    // 12 above the card's end, where its corner is 5 wide.
    expect(last.contains(Offset(1, size.height - 13)), isFalse);
    expect(last.contains(Offset(size.width - 1, size.height - 13)), isFalse);
    expect(last.contains(Offset(7, size.height - 13)), isTrue);
    final (first, firstSize) = ink('Milk run');
    expect(first.contains(Offset(1, firstSize.height - 1)), isTrue);
  });

  testWidgets('clearing the field clears the results', (tester) async {
    final engine = _engine()..searchResult = _found();
    await _open(tester, engine);
    await _type(tester, 'milk');
    expect(find.text('Milk run'), findsOneWidget);
    await tester.tap(find.byTooltip('Clear search'));
    await tester.pumpAndSettle();
    expect(find.text('Milk run'), findsNothing);
    expect(find.byTooltip('Clear search'), findsNothing);
  });

  testWidgets('Back closes search and the filters reset', (tester) async {
    final engine = await _open(tester);
    await _type(tester, 'milk');
    await _choose(tester, 'Status', 'Completed');
    expect(engine.queries.last.status, SearchStatusDto.completed);
    final handled = await tester.binding.handlePopRoute();
    expect(handled, isTrue);
    await tester.pumpAndSettle();
    expect(find.text('Search tasks'), findsNothing);
    expect(find.text('Buy milk'), findsOneWidget);

    await tester.tap(find.byTooltip('Search'));
    await tester.pumpAndSettle();
    expect(find.text('Open'), findsOneWidget);
    await _type(tester, 'milk');
    expect(engine.queries.last.status, SearchStatusDto.open);
  });

  group('a parent found', () {
    final parent = item('Groceries', id: 'groc');
    final subs = [item('Eggs', id: 'eggs'), item('Bread', id: 'bread')];

    FakeEngineApi engine() => _engine()
      ..views[_mine.key] = view(_mine, open: [node(parent, subs)])
      ..tasks['groc'] = parent
      ..searchResult = SearchResultDto(
        groups: [
          SearchGroupDto(
            list: _mine,
            count: 1,
            open: [
              SearchHitDto(task: parent, hasSubtasks: true, openSubtasks: 2),
            ],
            completed: const [],
          ),
        ],
        moreInCompleted: false,
        moreInDetails: false,
      );

    testWidgets('its editor does not offer Repeat', (tester) async {
      await _open(tester, engine());
      await _type(tester, 'groc');
      await tester.tap(find.text('Groceries'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Add date/time'));
      await tester.pumpAndSettle();
      final tile = find.widgetWithText(ListTile, 'Repeat');
      expect(tester.widget<ListTile>(tile).enabled, isFalse);
      expect(find.text('Tasks with subtasks can\'t repeat.'), findsOneWidget);
    });

    testWidgets('completing it counts its open subtasks', (tester) async {
      await _open(tester, engine());
      await _type(tester, 'groc');
      await tester.tap(find.byIcon(Icons.radio_button_unchecked));
      await tester.pumpAndSettle();
      expect(find.text('3 tasks completed'), findsOneWidget);
    });
  });

  testWidgets('completing a repeat names the next date', (tester) async {
    final water = item(
      'Water plants',
      id: 'water',
      when: const WhenDto.allDay('2026-12-04'),
      repeat: const RepeatRuleDto(
        freq: FreqDto.daily,
        interval: 1,
        weekdays: [],
        end: RepeatEndDto.never(),
      ),
    );
    final engine = _engine()
      ..execResult = const CommandOutputDto.successor('water2')
      ..tasks['water2'] = item(
        'Water plants',
        id: 'water2',
        when: const WhenDto.allDay('2026-12-05'),
      )
      ..searchResult = SearchResultDto(
        groups: [
          SearchGroupDto(
            list: _mine,
            count: 1,
            open: [
              SearchHitDto(task: water, hasSubtasks: false, openSubtasks: 0),
            ],
            completed: const [],
          ),
        ],
        moreInCompleted: false,
        moreInDetails: false,
      );
    await _open(tester, engine);
    await _type(tester, 'water');
    await tester.tap(find.byIcon(Icons.radio_button_unchecked));
    await tester.pumpAndSettle();
    expect(find.text('Task completed. Next: Tomorrow'), findsOneWidget);
  });

  testWidgets('back from the editor leaves the keyboard closed', (
    tester,
  ) async {
    final engine = _engine()
      ..searchResult = _found()
      ..tasks['milk'] = _milk;
    await _open(tester, engine);
    FocusNode field() =>
        tester.widget<EditableText>(find.byType(EditableText).first).focusNode;
    // Opening search focuses the field.
    expect(field().hasFocus, isTrue);
    await _type(tester, 'milk');
    await tester.tap(find.text('Milk run'));
    await tester.pumpAndSettle();
    expect(find.text('Search tasks'), findsNothing);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Milk run'), findsOneWidget);
    expect(field().hasFocus, isFalse);
    expect(tester.testTextInput.isVisible, isFalse);
    // A tap on the field still focuses it.
    await tester.tap(find.byType(TextField));
    await tester.pumpAndSettle();
    expect(field().hasFocus, isTrue);
  });

  group('a chosen list renamed or deleted meanwhile', () {
    final chores = summary('Chores', open: 1);

    Finder chip(String label) => find.descendant(
      of: find.byType(FilterChip),
      matching: find.text(label),
    );

    Future<TestApp> pick(WidgetTester tester, FakeEngineApi engine) async {
      _phone(tester);
      final app = await pumpVelvet(tester, engine);
      await tester.tap(find.byTooltip('Search'));
      await tester.pumpAndSettle();
      await _type(tester, 'milk');
      await tester.tap(find.byTooltip('Lists'));
      await tester.pumpAndSettle();
      await tester.tap(find.widgetWithText(CheckboxListTile, 'Errands'));
      await tester.pumpAndSettle();
      await tester.tap(find.widgetWithText(CheckboxListTile, 'Chores'));
      await tester.pumpAndSettle();
      await tester.tapAt(const Offset(10, 10));
      await tester.pumpAndSettle();
      expect(chip('2 lists'), findsOneWidget);
      return app;
    }

    FakeEngineApi three() => _engine()
      ..listsResult = [_mine, _errands, chores]
      ..views[chores.key] = view(chores);

    testWidgets('one left: the chip names it', (tester) async {
      final engine = three();
      final app = await pick(tester, engine);
      // Errands renamed: its key is gone.
      final jobs = summary('Jobs', open: 1);
      engine
        ..listsResult = [_mine, jobs, chores]
        ..views[jobs.key] = view(jobs);
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(chip('Chores'), findsOneWidget);
      expect(chip('2 lists'), findsNothing);
      expect(engine.queries.last.lists, [chores.key]);
    });

    testWidgets('none left: all lists', (tester) async {
      final engine = three();
      final app = await pick(tester, engine);
      engine.listsResult = [_mine];
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(chip('All lists'), findsOneWidget);
      expect(engine.queries.last.lists, isNull);
    });
  });

  testWidgets('a completed row stays a moment, then goes', (tester) async {
    final engine = _engine()
      ..searchResult = _found()
      ..tasks['milk'] = _milk;
    await _open(tester, engine);
    await _type(tester, 'milk');
    // The core no longer finds it once completed.
    engine.searchResult = SearchResultDto(
      groups: [
        SearchGroupDto(
          list: _mine,
          count: 1,
          open: [_found().groups.first.open[1]],
          completed: const [],
        ),
        _found().groups[1],
      ],
      moreInCompleted: false,
      moreInDetails: false,
    );
    await tester.tap(find.byIcon(Icons.radio_button_unchecked).first);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text('Milk run'), findsOneWidget);
    expect(find.text('Task completed'), findsOneWidget);
    await tester.pump(const Duration(milliseconds: 200));
    await tester.pumpAndSettle();
    expect(find.text('Milk run'), findsNothing);
    expect(find.text('Oat milk'), findsOneWidget);
  });
}
