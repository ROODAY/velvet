import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/home/chips.dart';
import 'package:velvet/src/ui/home/date_heading.dart';
import 'package:velvet/src/ui/scope.dart';
import 'package:velvet/src/ui/theme.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

const _key = ListKeyDto.myTasks();

ListSummaryDto _mine({SortModeDto sort = SortModeDto.myOrder}) =>
    ListSummaryDto(key: _key, name: 'My Tasks', sort: sort, openCount: 1);

/// My Tasks with [open]; each task can be opened.
FakeEngineApi _engine(
  List<TaskNodeDto> open, {
  SortModeDto sort = SortModeDto.myOrder,
  List<TaskItemDto> completed = const [],
}) {
  final mine = _mine(sort: sort);
  final e = FakeEngineApi()
    ..listsResult = [mine]
    ..views[_key] = view(mine, open: open, completed: completed);
  for (final t in [...open.map((n) => n.task), ...completed]) {
    e.tasks[t.id] = t;
  }
  return e;
}

Color? _color(WidgetTester tester, String text) =>
    tester.widget<Text>(find.text(text)).style!.color;

ColorScheme _scheme(WidgetTester tester) =>
    Theme.of(tester.element(find.byType(Scaffold).first)).colorScheme;

Future<void> _open(WidgetTester tester, String title) async {
  await tester.tap(find.text(title));
  await tester.pumpAndSettle();
}

Future<void> _back(WidgetTester tester) async {
  await tester.binding.handlePopRoute();
  await tester.pumpAndSettle();
}

Future<void> _choose(WidgetTester tester, Finder choice) async {
  await tester.ensureVisible(choice);
  await tester.tap(choice);
  await tester.pumpAndSettle();
}

List<TaskPatchDto> _patches(FakeEngineApi e) => [
  for (final c in e.commands.whereType<CommandDto_UpdateTask>()) c.patch,
];

void main() {
  test('a heading\'s key tells every priority from no priority', () {
    final keys = {
      for (final p in [null, 'null', '', 'none', 'H'])
        headingKey(HeadingDto.priority(p)),
    };
    expect(keys, hasLength(5));
  });

  group('the line under a title', () {
    testWidgets('priority, dates, then tags', (tester) async {
      final handle = tester.ensureSemantics();
      await pumpVelvet(
        tester,
        _engine([
          node(
            item(
              'Pay',
              when: const WhenDto.allDay('2026-12-04'),
              deadline: '2026-12-05',
              priority: 'H',
              tags: const ['bank', 'home'],
            ),
          ),
        ]),
      );
      final wrap = tester.widget<Wrap>(
        find.ancestor(of: find.text('High'), matching: find.byType(Wrap)),
      );
      expect(wrap.children.map((c) => c.runtimeType), [
        PriorityChip,
        DateChip,
        DeadlineChip,
        TagChip,
        TagChip,
      ]);
      expect(find.text('#bank'), findsOneWidget);
      expect(find.text('#home'), findsOneWidget);
      expect(find.bySemanticsLabel(RegExp('Priority high')), findsOneWidget);
      expect(find.bySemanticsLabel(RegExp('Tag bank')), findsOneWidget);
      handle.dispose();
    });

    for (final theme in [ThemeChoice.light, ThemeChoice.dark]) {
      testWidgets('the colours, ${theme.name}', (tester) async {
        await pumpVelvet(
          tester,
          _engine([
            node(item('a', priority: 'H')),
            node(item('b', priority: 'M')),
            node(item('c', priority: 'L')),
            node(item('d', priority: 'later')),
          ]),
          theme: theme,
        );
        final dark = theme == ThemeChoice.dark;
        expect(_color(tester, 'High'), Color(dark ? 0xFFFF9B6B : 0xFFB93A0B));
        expect(_color(tester, 'Medium'), Color(dark ? 0xFF7CB8FF : 0xFF0B62BD));
        expect(_color(tester, 'Low'), Color(dark ? 0xFF5FD0C0 : 0xFF0F706A));
        expect(_color(tester, 'later'), _scheme(tester).onSurfaceVariant);
        expect(find.byIcon(Icons.flag), findsNWidgets(3));
        expect(find.byIcon(Icons.outlined_flag), findsOneWidget);
      });
    }

    testWidgets('one of the user\'s own spelled High is grey', (tester) async {
      await pumpVelvet(tester, _engine([node(item('a', priority: 'High'))]));
      expect(_color(tester, 'High'), _scheme(tester).onSurfaceVariant);
      expect(find.byIcon(Icons.outlined_flag), findsOneWidget);
    });

    testWidgets('a very long tag is cut, not overflowing', (tester) async {
      await pumpVelvet(
        tester,
        _engine([
          node(item('a', tags: ['x' * 300, 'short'])),
          node(item('b', priority: 'y' * 300)),
        ]),
      );
      expect(tester.takeException(), isNull);
      final row = tester.getSize(find.byType(TagChip).first);
      expect(row.height, lessThan(30));
      expect(tester.getSize(find.byType(PriorityChip)).height, lessThan(30));
    });

    testWidgets('a completed row has neither, its page both', (tester) async {
      final done = item(
        'Done',
        completed: true,
        completedAt: DateTime.utc(2026, 12, 3).millisecondsSinceEpoch,
        priority: 'M',
        tags: const ['errand'],
      );
      await pumpVelvet(tester, _engine(const [], completed: [done]));
      await tester.tap(find.text('Completed (1)'));
      await tester.pumpAndSettle();
      expect(find.text('Medium'), findsNothing);
      expect(find.text('#errand'), findsNothing);
      await _open(tester, 'Done');
      expect(
        tester
            .widget<ChoiceChip>(find.widgetWithText(ChoiceChip, 'Medium'))
            .selected,
        isTrue,
      );
    });

    testWidgets('a tap on a tag in a row opens the task', (tester) async {
      await pumpVelvet(
        tester,
        _engine([
          node(item('Buy', tags: const ['errand'])),
        ]),
      );
      await tester.tap(find.text('#errand'));
      await tester.pumpAndSettle();
      expect(find.text('Mark completed'), findsOneWidget);
    });

    testWidgets('the agenda keeps its own chips between them', (tester) async {
      final t = item(
        'Buy',
        when: const WhenDto.allDay('2026-12-04'),
        priority: 'L',
        tags: const ['errand'],
      );
      final engine = _engine([node(t)])
        ..agendaResult = AgendaViewDto(
          days: [
            AgendaDayDto(
              heading: const HeadingDto.today(),
              rows: [
                AgendaRowDto(
                  kind: AgendaKindDto.date,
                  day: '2026-12-04',
                  task: t,
                  list: _key,
                  listName: 'My Tasks',
                  hasSubtasks: false,
                  openSubtasks: 0,
                ),
              ],
            ),
          ],
        );
      await pumpVelvet(tester, engine);
      await tester.tap(find.byIcon(Icons.event));
      await tester.pumpAndSettle();
      final wrap = tester.widget<Wrap>(
        find.ancestor(of: find.text('Low'), matching: find.byType(Wrap)),
      );
      expect(wrap.children.map((c) => c.runtimeType), [
        PriorityChip,
        ListChip,
        TagChip,
      ]);
    });
  });

  group('sorted by priority', () {
    testWidgets('headings go by the priority, not its text', (tester) async {
      tester.view.physicalSize = const Size(412, 915) * 3;
      tester.view.devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      HeadingDto p([String? v]) => HeadingDto.priority(v);
      await pumpVelvet(
        tester,
        _engine([
          node(item('a', priority: 'H'), const [], p('H')),
          node(item('b', priority: 'High'), const [], p('High')),
          node(item('c', priority: 'Past'), const [], p('Past')),
          node(item('d', priority: 'Today'), const [], p('Today')),
          node(item('e'), const [], p()),
        ], sort: SortModeDto.priority),
      );
      // Two headings read "High": one row's key must not clash with the
      // other's, and none is coloured as a date.
      expect(tester.takeException(), isNull);
      expect(find.text('No priority'), findsOneWidget);
      final grey = _scheme(tester).onSurfaceVariant;
      for (final own in ['Past', 'Today']) {
        // The heading, and the chip under the title.
        expect(find.text(own), findsNWidgets(2));
        for (final t in tester.widgetList<Text>(find.text(own))) {
          expect(t.style!.color, grey);
        }
      }
      expect(find.text('High'), findsNWidgets(4));
      // No dragging.
      final engine = tester
          .widget<VelvetScope>(find.byType(VelvetScope))
          .engine;
      final g = await tester.startGesture(tester.getCenter(find.text('a')));
      await tester.pump(const Duration(milliseconds: 700));
      await g.moveBy(const Offset(0, 200));
      await g.up();
      await tester.pumpAndSettle();
      expect((engine as FakeEngineApi).commands, isEmpty);
    });

    testWidgets('both sort sheets offer it, after Deadline', (tester) async {
      final engine = _engine([node(item('a'))]);
      await pumpVelvet(tester, engine);
      void inOrder() {
        final tops = [
          for (final label in ['Deadline', 'Priority', 'Title'])
            tester.getTopLeft(find.text(label)).dy,
        ];
        expect(tops, [...tops]..sort());
      }

      await tester.tap(find.byTooltip('Change sort order'));
      await tester.pumpAndSettle();
      inOrder();
      await tester.tap(find.text('Priority'));
      await tester.pumpAndSettle();
      expect(
        engine.commands.last,
        const CommandDto.setListSort(list: _key, sort: SortModeDto.priority),
      );
      await tester.tap(find.byIcon(Icons.star).first);
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Change sort order'));
      await tester.pumpAndSettle();
      inOrder();
      await tester.tap(find.text('Priority'));
      await tester.pumpAndSettle();
      expect(
        engine.commands.last,
        const CommandDto.setStarredSort(sort: SortModeDto.priority),
      );
    });
  });

  group('the task page', () {
    Finder choice(String label) => find.widgetWithText(ChoiceChip, label);
    bool selected(WidgetTester tester, Finder f) =>
        tester.widget<ChoiceChip>(f).selected;

    testWidgets("follows another device's change", (tester) async {
      final engine = _engine([node(item('Buy', priority: 'H'))]);
      final app = await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      engine.tasks['Buy'] = item('Buy', priority: 'L');
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(selected(tester, choice('Low')), isTrue);
      // The value it had before is a change again.
      await _choose(tester, choice('High'));
      await _back(tester);
      expect(_patches(engine).single.priority, const PatchPriority.set_('H'));
    });

    testWidgets("keeps the choice made here over another device's", (
      tester,
    ) async {
      final engine = _engine([node(item('Buy', priority: 'H'))]);
      final app = await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      await _choose(tester, choice('Medium'));
      engine.tasks['Buy'] = item('Buy');
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(selected(tester, choice('Medium')), isTrue);
      // Set there too: nothing left to save.
      engine.tasks['Buy'] = item('Buy', priority: 'M');
      app.views.refresh();
      await tester.pumpAndSettle();
      await _back(tester);
      expect(_patches(engine), isEmpty);
    });

    testWidgets('a change saved in the background, then set back', (
      tester,
    ) async {
      final engine = _engine([node(item('Buy', priority: 'H'))]);
      await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      await _choose(tester, choice('Low'));
      for (final fails in [true, false]) {
        if (fails) engine.failNextRaw = StateError('boom');
        final gate = engine.execGate = Completer<void>();
        tester.binding.handleAppLifecycleStateChanged(
          AppLifecycleState.inactive,
        );
        tester.binding.handleAppLifecycleStateChanged(
          AppLifecycleState.resumed,
        );
        if (!fails) engine.tasks['Buy'] = item('Buy', priority: 'L');
        gate.complete();
        engine.execGate = null;
        await tester.pumpAndSettle();
        expect(selected(tester, choice('Low')), isTrue);
      }
      await _choose(tester, choice('High'));
      await _back(tester);
      expect(
        [for (final p in _patches(engine)) p.priority],
        [
          for (final p in ['L', 'L', 'H']) PatchPriority.set_(p),
        ],
      );
    });

    testWidgets('sets a priority, and nothing else', (tester) async {
      final engine = _engine([node(item('Buy'))]);
      await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      expect(selected(tester, choice('None')), isTrue);
      await _choose(tester, choice('High'));
      expect(selected(tester, choice('High')), isTrue);
      await _back(tester);
      final p = _patches(engine).single;
      expect(p.priority, const PatchPriority.set_('H'));
      expect(p.title, isNull);
      expect(p.when, const PatchWhen.keep());
    });

    testWidgets('None clears it; picking it back sends nothing', (
      tester,
    ) async {
      final engine = _engine([node(item('Buy', priority: 'H'))]);
      await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      await _choose(tester, choice('Low'));
      await _choose(tester, choice('High'));
      await _back(tester);
      expect(engine.commands, isEmpty);
      await _open(tester, 'Buy');
      await _choose(tester, choice('None'));
      await _back(tester);
      expect(_patches(engine).single.priority, const PatchPriority.clear());
    });

    testWidgets('one of the user\'s own shows until another is picked', (
      tester,
    ) async {
      final engine = _engine([node(item('Buy', priority: 'None'))]);
      await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      // Spelled as a choice of Velvet's: the last one is the task's.
      expect(choice('None'), findsNWidgets(2));
      expect(selected(tester, choice('None').first), isFalse);
      expect(selected(tester, choice('None').last), isTrue);
      await _choose(tester, choice('Medium'));
      expect(choice('None'), findsOneWidget);
      await _back(tester);
      expect(_patches(engine).single.priority, const PatchPriority.set_('M'));
    });

    testWidgets('a very long one of the user\'s own fits', (tester) async {
      await pumpVelvet(
        tester,
        _engine([node(item('Buy', priority: 'z' * 200))]),
      );
      await _open(tester, 'Buy');
      expect(tester.takeException(), isNull);
    });

    testWidgets('leaving the app saves it once', (tester) async {
      final engine = _engine([node(item('Buy'))]);
      await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      await _choose(tester, choice('High'));
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pumpAndSettle();
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pumpAndSettle();
      await _back(tester);
      expect(_patches(engine), hasLength(1));
    });

    testWidgets('a refused repeat does not lose it', (tester) async {
      const daily = RepeatRuleDto(
        freq: FreqDto.daily,
        interval: 1,
        weekdays: [],
        end: RepeatEndDto.never(),
      );
      final engine =
          _engine([
              node(
                item(
                  'Buy',
                  when: const WhenDto.allDay('2026-12-04'),
                  repeat: daily,
                ),
              ),
            ])
            ..refuseCommand = (c) =>
                c is CommandDto_UpdateTask &&
                    c.patch.repeat is! PatchRepeat_Keep
                ? const VelvetException('invalid_input', 'no')
                : null;
      await pumpVelvet(tester, engine);
      await _open(tester, 'Buy');
      await tester.tap(find.byTooltip('End repeating'));
      await tester.pump();
      await _choose(tester, choice('High'));
      await _back(tester);
      expect(find.text('Mark completed'), findsOneWidget);
      await _back(tester);
      final last = _patches(engine).last;
      expect(last.repeat, const PatchRepeat.keep());
      expect(last.priority, const PatchPriority.set_('H'));
    });
  });

  testWidgets('the add sheet sets a priority', (tester) async {
    final engine = _engine([node(item('Buy'))]);
    await pumpVelvet(tester, engine);
    await tester.tap(find.byTooltip('Create new task'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Set priority'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Medium'));
    await tester.pumpAndSettle();
    final button = find.byTooltip('Priority: Medium');
    expect(button, findsOneWidget);
    final icon = tester.widget<Icon>(
      find.descendant(of: button, matching: find.byType(Icon)),
    );
    expect(icon.icon, Icons.flag);
    expect(icon.color, priorityColor(_scheme(tester), 'M'));
    // None again.
    await tester.tap(button);
    await tester.pumpAndSettle();
    await tester.tap(find.text('None'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Set priority'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('High'));
    await tester.pumpAndSettle();
    await tester.enterText(find.widgetWithText(TextField, 'New task'), 'New');
    await tester.pump();
    await tester.tap(find.widgetWithText(TextButton, 'Save'));
    await tester.pumpAndSettle();
    final add = engine.commands.single as CommandDto_AddTask;
    expect(add.field0.priority, 'H');
  });
}
