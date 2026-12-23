import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/ui/search/search_screen.dart';
import 'package:velvet/src/ui/tags/edit_tags_screen.dart';
import 'package:velvet/src/ui/task/date_fields.dart';
import 'package:velvet/src/ui/task/task_detail_screen.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

const _key = ListKeyDto.myTasks();

/// Keeps the tasks' tags as the core does: saves, renames, merges, deletes and
/// one Undo.
class _TagEngine extends FakeEngineApi {
  _TagEngine(Map<String, List<String>> tags, {this.done = const []}) {
    tags.forEach(_put);
    _publish();
  }

  /// The completed tasks.
  final List<String> done;
  Map<String, List<String>>? _before;

  Map<String, List<String>> get byTask => {
    for (final t in tasks.values) t.id: t.tags,
  };

  void _put(String id, List<String> tags) => tasks[id] = item(
    id,
    completed: done.contains(id),
    completedAt: done.contains(id) ? 0 : null,
    tags: [...tags]..sort(),
  );

  void _publish() {
    final mine = summary('My Tasks');
    listsResult = [mine];
    views[_key] = view(
      mine,
      open: [
        for (final t in tasks.values)
          if (!t.completed) node(t),
      ],
      completed: [
        for (final t in tasks.values)
          if (t.completed) t,
      ],
    );
    final all = {for (final t in byTask.values) ...t}.toList()..sort();
    int count(String tag, {required bool openOnly}) => tasks.values
        .where((t) => t.tags.contains(tag) && !(openOnly && t.completed))
        .length;
    tagsResult = [
      for (final t in all)
        TagSummaryDto(
          name: t,
          openCount: count(t, openOnly: true),
          totalCount: count(t, openOnly: false),
        ),
    ];
  }

  /// Another device's change.
  void set(String id, List<String> tags) {
    _put(id, tags);
    _publish();
  }

  @override
  Future<CommandOutputDto> exec(CommandDto cmd) async {
    final out = await super.exec(cmd);
    final now = byTask;
    final Map<String, List<String>> next;
    switch (cmd) {
      case CommandDto_UpdateTask(:final id, :final patch):
        next = {
          ...now,
          id: {
            ...now[id]!,
            ...patch.addTags,
          }.difference({...patch.removeTags}).toList(),
        };
      case CommandDto_RenameTag(:final tag, :final name, :final merge):
        if (!merge && tagsResult.any((t) => t.name == name)) {
          throw const VelvetException('duplicate_tag_name', 'exists');
        }
        next = now.map(
          (id, v) =>
              MapEntry(id, {for (final t in v) t == tag ? name : t}.toList()),
        );
      case CommandDto_DeleteTag(:final tag):
        next = now.map(
          (id, v) => MapEntry(id, [
            for (final t in v)
              if (t != tag) t,
          ]),
        );
      case CommandDto_Undo():
        next = _before!;
      default:
        return out;
    }
    _before = now;
    next.forEach(_put);
    _publish();
    return cmd is CommandDto_Undo ? const CommandOutputDto.undone(true) : out;
  }

  @override
  SearchResultDto search(SearchQueryDto query, String today) {
    super.search(query, today);
    final hits = [
      for (final t in tasks.values)
        if (t.tags.any((x) => query.tags?.contains(x) ?? false))
          SearchHitDto(task: t, hasSubtasks: false, openSubtasks: 0),
    ];
    return SearchResultDto(
      groups: [
        if (hits.isNotEmpty)
          SearchGroupDto(
            list: listsResult.first,
            count: hits.length,
            open: hits,
            completed: const [],
          ),
      ],
      moreInCompleted: false,
      moreInDetails: false,
    );
  }

  List<TaskPatchDto> get patches => [
    for (final c in commands.whereType<CommandDto_UpdateTask>()) c.patch,
  ];
}

Future<TestApp> _pump(WidgetTester tester, FakeEngineApi engine) {
  tester.view.physicalSize = const Size(412, 915) * 3;
  tester.view.devicePixelRatio = 3;
  addTearDown(tester.view.reset);
  return pumpVelvet(tester, engine);
}

Future<void> _tap(WidgetTester tester, Finder f) async {
  await tester.tap(f);
  await tester.pumpAndSettle();
}

Future<void> _back(WidgetTester tester) async {
  await tester.binding.handlePopRoute();
  await tester.pumpAndSettle();
}

/// The task page's chip of [tag].
Finder _chip(String tag) => find.widgetWithText(OutlinedInputChip, '#$tag');

final _pickerField = find.widgetWithText(TextField, 'Search or create tags');

/// The picker's row of [tag].
Finder _row(String tag) => find.widgetWithText(CheckboxListTile, '#$tag');

bool _ticked(WidgetTester tester, String tag) =>
    tester.widget<CheckboxListTile>(_row(tag)).value!;

List<String> _rows(WidgetTester tester) => [
  for (final w in tester.widgetList<CheckboxListTile>(
    find.byType(CheckboxListTile),
  ))
    (w.title! as Text).data!,
];

/// Opens [task]'s page, and its picker.
Future<void> _openPicker(WidgetTester tester, String task) async {
  await _tap(tester, find.text(task));
  await _tap(tester, find.text('Add tags'));
}

Future<void> _type(WidgetTester tester, String text) async {
  await tester.enterText(_pickerField, text);
  await tester.pumpAndSettle();
}

Future<void> _enter(WidgetTester tester) async {
  await tester.testTextInput.receiveAction(TextInputAction.done);
  await tester.pumpAndSettle();
}

Future<void> _rename(WidgetTester tester, String tag, String to) async {
  await _tap(tester, find.byTooltip('Rename $tag'));
  await tester.enterText(
    find.descendant(
      of: find.byType(AlertDialog),
      matching: find.byType(TextField),
    ),
    to,
  );
  await tester.pump();
  await _tap(tester, find.widgetWithText(TextButton, 'Rename'));
}

/// A phone on its side, the keyboard open.
void _landscape(WidgetTester tester, double textScale) {
  tester.view.physicalSize = const Size(800, 360) * 3;
  tester.view.padding = const FakeViewPadding(top: 24 * 3);
  tester.view.viewInsets = const FakeViewPadding(bottom: 200 * 3);
  tester.platformDispatcher.textScaleFactorTestValue = textScale;
  addTearDown(tester.platformDispatcher.clearAllTestValues);
}

/// Leaves the app and comes back, which saves the page's draft.
Future<void> _away(WidgetTester tester) async {
  tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
  tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  await tester.pumpAndSettle();
}

void main() {
  group('the picker', () {
    testWidgets('ticks several, and saves only what changed', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand', 'home'],
        'Call': ['phone', 'work'],
      });
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      expect(_rows(tester), ['#errand', '#home', '#phone', '#work']);
      expect(_ticked(tester, 'errand'), isTrue);
      expect(_ticked(tester, 'phone'), isFalse);
      await _tap(tester, _row('phone'));
      await _tap(tester, _row('work'));
      await _tap(tester, _row('home'));
      // Unticked, it stays listed.
      expect(_ticked(tester, 'home'), isFalse);
      await _back(tester);
      expect(_chip('phone'), findsOneWidget);
      expect(_chip('home'), findsNothing);
      await _back(tester);
      final p = engine.patches.single;
      expect(p.addTags, ['phone', 'work']);
      expect(p.removeTags, ['home']);
      expect(p.title, isNull);
    });

    testWidgets('ticked and unticked again sends nothing', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
        'Call': ['phone'],
      });
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      for (final t in ['phone', 'errand', 'phone', 'errand']) {
        await _tap(tester, _row(t));
      }
      await _back(tester);
      await _back(tester);
      expect(engine.commands, isEmpty);
    });

    testWidgets('typing finds tags only on completed tasks too', (
      tester,
    ) async {
      final engine = _TagEngine(
        {
          'Buy': [],
          'Old': ['garden'],
        },
        done: ['Old'],
      );
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      expect(_rows(tester), isEmpty);
      await _type(tester, '#gar');
      expect(_rows(tester), ['#garden']);
      expect(find.text('Create #gar'), findsOneWidget);
    });

    testWidgets('creates a tag; one that differs only in case comes first', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': [],
        'Call': ['an-errand', 'Errand'],
      });
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      await _type(tester, 'errand');
      expect(_rows(tester), ['#Errand', '#an-errand']);
      await _tap(tester, find.text('Create #errand'));
      expect(_ticked(tester, 'errand'), isTrue);
      await _type(tester, 'two words');
      await _tap(tester, find.text('Create #two-words'));
      // An existing name offers no second one.
      await _type(tester, 'Errand');
      expect(find.textContaining('Create'), findsNothing);
      await _back(tester);
      await _back(tester);
      expect(engine.patches.single.addTags, ['errand', 'two-words']);
    });

    testWidgets('Enter ticks the tag typed and never unticks it', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['home'],
        'Call': ['errand', 'errands'],
      });
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      // Ticked already: it stays.
      await _type(tester, 'home');
      await _enter(tester);
      expect(_ticked(tester, 'home'), isTrue);
      // A trailing space is no part of the name.
      await _type(tester, 'errand ');
      expect(find.textContaining('Create'), findsNothing);
      await _enter(tester);
      expect(_ticked(tester, 'errand'), isTrue);
      // Only the start of a tag: a new one.
      await _type(tester, 'erran');
      await _enter(tester);
      expect(_ticked(tester, 'erran'), isTrue);
      expect(_ticked(tester, 'errands'), isFalse);
      await _back(tester);
      await _back(tester);
      expect(
        engine.patches.single.addTags,
        unorderedEquals(['errand', 'erran']),
      );
    });

    testWidgets('says why a name is refused', (tester) async {
      final engine = _TagEngine({'Buy': []})..refusedTags = {'TODO'};
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      expect(
        find.text('No tags yet. Type a name to create one.'),
        findsOneWidget,
      );
      await _type(tester, 'TODO');
      expect(find.text("A tag can't be that."), findsOneWidget);
      expect(find.textContaining('Create'), findsNothing);
      await _enter(tester);
      await _back(tester);
      await _back(tester);
      expect(engine.commands, isEmpty);
    });

    testWidgets('a tag that breaks the rules is offered only where it is', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': [],
        'Call': ['TODO', '#x', 'phone'],
      })..refusedTags = {'TODO'};
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      expect(_rows(tester), ['#phone']);
      await _type(tester, 'todo');
      expect(_rows(tester), isEmpty);
      await _back(tester);
      await _back(tester);
      await _openPicker(tester, 'Call');
      expect(_rows(tester), ['##x', '#phone', '#TODO']);
      await _tap(tester, _row('TODO'));
      await _back(tester);
      await _back(tester);
      expect(engine.patches.single.removeTags, ['TODO']);
    });

    testWidgets('once the app was left, a tag that breaks the rules and was '
        'unticked is no longer offered', (tester) async {
      final engine = _TagEngine({
        'Buy': ['TODO', 'phone'],
      })..refusedTags = {'TODO'};
      await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      await _tap(tester, _row('TODO'));
      // Until it is saved it can be ticked again.
      expect(_ticked(tester, 'TODO'), isFalse);
      engine.failNextRaw = StateError('boom');
      await _away(tester);
      expect(_ticked(tester, 'TODO'), isFalse);
      await _away(tester);
      expect(engine.byTask['Buy'], ['phone']);
      expect(_rows(tester), ['#phone']);
    });

    testWidgets("follows another device's change, over the ticks here", (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand', 'home'],
        'Call': ['phone', 'work'],
      });
      final app = await _pump(tester, engine);
      await _openPicker(tester, 'Buy');
      await _tap(tester, _row('phone'));
      engine.set('Buy', ['home', 'work']);
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(
        [
          for (final t in ['errand', 'home', 'phone', 'work'])
            _ticked(tester, t),
        ],
        [false, true, true, true],
      );
      await _back(tester);
      await _back(tester);
      expect(engine.byTask['Buy'], ['home', 'phone', 'work']);
    });

    for (final scale in [1.0, 2.0]) {
      testWidgets('works in landscape over the keyboard, text at $scale', (
        tester,
      ) async {
        final engine = _TagEngine({
          'Buy': [],
          'Call': ['errand', 'home', 'phone', 'work'],
        })..refusedTags = {'TODO'};
        await _pump(tester, engine);
        await _openPicker(tester, 'Buy');
        _landscape(tester, scale);
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        await _type(tester, 'TODO');
        expect(find.text("A tag can't be that.").hitTestable(), findsOneWidget);
        await _type(tester, 'new');
        await _tap(tester, find.text('Create #new').hitTestable());
        expect(_row('errand').hitTestable(), findsOneWidget);
        final list = find.descendant(
          of: find.byType(BottomSheet),
          matching: find.byType(ListView),
        );
        await tester.dragUntilVisible(
          find.text('Edit tags').hitTestable(),
          list,
          const Offset(0, -30),
        );
        expect(find.text('Edit tags').hitTestable(), findsOneWidget);
        expect(tester.takeException(), isNull);
      });
    }

    testWidgets('fits above the keyboard with large text', (tester) async {
      final engine = _TagEngine({
        'Buy': ['x' * 200, 'errand'],
      });
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await tester.ensureVisible(find.text('Add tags'));
      await tester.pumpAndSettle();
      await _tap(tester, find.text('Add tags'));
      tester.view.viewInsets = const FakeViewPadding(bottom: 350 * 3);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(find.text('Edit tags').hitTestable(), findsOneWidget);
    });
  });

  group('the task page', () {
    testWidgets('a completed task shows its tags', (tester) async {
      final engine = _TagEngine(
        {
          'Old': ['errand'],
        },
        done: ['Old'],
      );
      await _pump(tester, engine);
      await _tap(tester, find.text('Completed (1)'));
      await _tap(tester, find.text('Old'));
      expect(_chip('errand'), findsOneWidget);
    });

    testWidgets('a tag another device changes is not written back', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand', 'home'],
      });
      final app = await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await _tap(tester, find.byTooltip('Remove tag home'));
      engine.set('Buy', ['home', 'shop']);
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(_chip('errand'), findsNothing);
      expect(_chip('shop'), findsOneWidget);
      expect(_chip('home'), findsNothing);
      await _back(tester);
      expect(engine.patches.single.addTags, isEmpty);
      expect(engine.patches.single.removeTags, ['home']);
    });

    testWidgets('leaving the app saves the tags once', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      });
      final app = await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await _tap(tester, find.byTooltip('Remove tag errand'));
      final gate = engine.execGate = Completer<void>();
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      // A sync's change, before the save is through.
      app.views.refresh();
      await tester.pumpAndSettle();
      expect(_chip('errand'), findsNothing);
      gate.complete();
      engine.execGate = null;
      await tester.pumpAndSettle();
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pumpAndSettle();
      expect(_chip('errand'), findsNothing);
      await _back(tester);
      expect(engine.patches, hasLength(1));
      expect(engine.byTask['Buy'], isEmpty);
    });

    testWidgets('a failed save in the background keeps the changes', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand', 'home'],
      });
      await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await _tap(tester, find.byTooltip('Remove tag errand'));
      engine.failNextRaw = StateError('boom');
      final gate = engine.execGate = Completer<void>();
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pumpAndSettle();
      gate.complete();
      engine.execGate = null;
      await tester.pumpAndSettle();
      expect(_chip('errand'), findsNothing);
      await _back(tester);
      expect(engine.byTask['Buy'], ['home']);
    });
  });

  group('a tap on a tag of the task page', () {
    testWidgets('saves, then opens search with it in the page\'s place', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
        'Post': ['errand'],
      });
      await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await tester.enterText(find.byType(TextField).first, 'Buy');
      await _tap(tester, find.widgetWithText(ChoiceChip, 'High'));
      final gate = engine.execGate = Completer<void>();
      await _tap(tester, _chip('errand'));
      // Not before the save.
      expect(find.byType(SearchScreen), findsNothing);
      gate.complete();
      engine.execGate = null;
      await tester.pumpAndSettle();
      expect(engine.patches.single.priority, const PatchPriority.set_('H'));
      expect(find.byType(SearchScreen), findsOneWidget);
      expect(find.byType(TaskDetailScreen), findsNothing);
      expect(engine.queries.last.text, '');
      expect(engine.queries.last.tags, ['errand']);
      expect(find.text('Post'), findsOneWidget);
      // The results come first, not the keyboard.
      expect(tester.testTextInput.isVisible, isFalse);
      await _back(tester);
      expect(find.byType(SearchScreen), findsNothing);
      expect(find.text('Tasks'), findsOneWidget);
    });

    testWidgets('stays when the save fails, each time', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      })..refuseCommand = (_) => const VelvetException('storage', 'full');
      await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await _tap(tester, find.widgetWithText(ChoiceChip, 'High'));
      for (var i = 0; i < 2; i++) {
        await _tap(tester, _chip('errand'));
        expect(find.byType(TaskDetailScreen), findsOneWidget);
        expect(find.byType(SearchScreen), findsNothing);
      }
    });
  });

  group('Edit tags', () {
    Future<void> open(WidgetTester tester) async {
      await _tap(tester, find.byTooltip('More options'));
      await _tap(tester, find.text('Edit tags'));
      expect(find.byType(EditTagsScreen), findsOneWidget);
    }

    testWidgets('every tag with its open tasks', (tester) async {
      final engine = _TagEngine(
        {
          'Buy': ['errand'],
          'Post': ['errand'],
          'Old': ['garden'],
        },
        done: ['Old'],
      );
      await _pump(tester, engine);
      await open(tester);
      for (final (tag, count) in [('#errand', '2'), ('#garden', '0')]) {
        expect(
          find.descendant(
            of: find.widgetWithText(ListTile, tag),
            matching: find.text(count),
          ),
          findsOneWidget,
        );
      }
    });

    testWidgets('none yet', (tester) async {
      await _pump(tester, _TagEngine({'Buy': []}));
      await open(tester);
      expect(
        find.text("No tags yet. Add them on a task's page."),
        findsOneWidget,
      );
    });

    testWidgets('renames, with one Undo', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      });
      await _pump(tester, engine);
      await open(tester);
      // The space a keyboard adds is no part of the name.
      await _rename(tester, 'errand', '#shop ');
      expect(
        engine.commands.single,
        const CommandDto.renameTag(tag: 'errand', name: 'shop', merge: false),
      );
      expect(find.text('Renamed to #shop'), findsOneWidget);
      expect(find.byTooltip('Rename shop'), findsOneWidget);
      await _tap(tester, find.text('Undo'));
      expect(engine.commands.last, const CommandDto.undo());
      expect(find.byTooltip('Rename errand'), findsOneWidget);
    });

    testWidgets('the same name does nothing, a refused one says why', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      })..refusedTags = {'TODO'};
      await _pump(tester, engine);
      await open(tester);
      await _rename(tester, 'errand', 'errand ');
      expect(find.byType(AlertDialog), findsNothing);
      await _rename(tester, 'errand', 'TODO');
      expect(find.text("A tag can't be that."), findsOneWidget);
      expect(engine.commands, isEmpty);
    });

    for (final scale in [1.0, 2.0]) {
      testWidgets('its dialog works in landscape, text at $scale', (
        tester,
      ) async {
        final engine = _TagEngine({
          'Buy': ['errand'],
        });
        await _pump(tester, engine);
        await open(tester);
        await _tap(tester, find.byTooltip('Rename errand'));
        _landscape(tester, scale);
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(find.byType(TextField).hitTestable(), findsOneWidget);
        expect(find.text('Cancel').hitTestable(), findsOneWidget);
        await tester.enterText(find.byType(TextField).last, 'shop');
        await tester.pumpAndSettle();
        await _tap(tester, find.text('Rename').hitTestable());
        expect(engine.byTask['Buy'], ['shop']);
      });
    }

    testWidgets('asks to merge into a tag that exists', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
        'Post': ['shop'],
      });
      await _pump(tester, engine);
      await open(tester);
      await _rename(tester, 'errand', 'shop');
      expect(find.text('Merge into #shop?'), findsOneWidget);
      await _tap(tester, find.text('Cancel').last);
      expect(engine.byTask['Buy'], ['errand']);
      await _tap(tester, find.widgetWithText(TextButton, 'Rename'));
      await _tap(tester, find.text('Merge'));
      expect(find.byType(AlertDialog), findsNothing);
      expect(engine.byTask['Buy'], ['shop']);
      expect(find.text('Merged into #shop'), findsOneWidget);
    });

    testWidgets('delete asks, and its text stays while it closes', (
      tester,
    ) async {
      final engine = _TagEngine(
        {
          'Buy': ['errand'],
          'Old': ['errand'],
        },
        done: ['Old'],
      );
      await _pump(tester, engine);
      await open(tester);
      await _tap(tester, find.byTooltip('Delete errand'));
      const title = 'Remove #errand from 2 tasks?';
      expect(find.text(title), findsOneWidget);
      await _tap(tester, find.text('Cancel'));
      expect(engine.commands, isEmpty);
      await _tap(tester, find.byTooltip('Delete errand'));
      await tester.tap(find.text('Remove'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 30));
      expect(engine.tagsResult, isEmpty);
      expect(find.text(title), findsOneWidget);
      await tester.pumpAndSettle();
      expect(find.text('#errand removed'), findsOneWidget);
      await _tap(tester, find.text('Undo'));
      expect(engine.byTask['Old'], ['errand']);
    });

    testWidgets('a rename that waited is told, its dialog closed', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      });
      await _pump(tester, engine);
      await open(tester);
      final gate = engine.execGate = Completer<void>();
      await _rename(tester, 'errand', 'shop');
      await _tap(tester, find.text('Cancel'));
      // Edit tags left too.
      await _back(tester);
      expect(find.byType(EditTagsScreen), findsNothing);
      engine.execGate = null;
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.text('Renamed to #shop'), findsOneWidget);
      await _tap(tester, find.text('Undo'));
      expect(engine.byTask['Buy'], ['errand']);
    });

    testWidgets('a rename done as its dialog closes leaves the page', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      });
      await _pump(tester, engine);
      await open(tester);
      final gate = engine.execGate = Completer<void>();
      await _rename(tester, 'errand', 'shop');
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.byType(EditTagsScreen), findsOneWidget);
      expect(find.text('Renamed to #shop'), findsOneWidget);
    });

    testWidgets('a rename cancelled while it waited asks no merge', (
      tester,
    ) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
        'Post': ['shop'],
      });
      await _pump(tester, engine);
      await open(tester);
      final gate = engine.execGate = Completer<void>();
      await _rename(tester, 'errand', 'shop');
      await tester.tap(find.text('Cancel'));
      await tester.pump();
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.byType(AlertDialog), findsNothing);
      expect(engine.byTask['Buy'], ['errand']);
    });

    testWidgets('a delete that waited is told, Edit tags left', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      });
      await _pump(tester, engine);
      await open(tester);
      final gate = engine.execGate = Completer<void>();
      await _tap(tester, find.byTooltip('Delete errand'));
      await _tap(tester, find.text('Remove'));
      await _back(tester);
      expect(find.byType(EditTagsScreen), findsNothing);
      engine.execGate = null;
      gate.complete();
      await tester.pumpAndSettle();
      expect(find.text('#errand removed'), findsOneWidget);
      await _tap(tester, find.text('Undo'));
      expect(engine.byTask['Buy'], ['errand']);
    });

    testWidgets("is reached from a short screen's menu", (tester) async {
      await _pump(tester, _TagEngine({'Buy': []}));
      tester.view.physicalSize = const Size(700, 320) * 3;
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      await tester.pumpAndSettle();
      await _tap(tester, find.byTooltip('More options'));
      expect(tester.takeException(), isNull);
      await tester.dragUntilVisible(
        find.text('Edit tags'),
        find.descendant(
          of: find.byType(BottomSheet),
          matching: find.byType(ListView),
        ),
        const Offset(0, -80),
      );
      await tester.pumpAndSettle();
      await _tap(tester, find.text('Edit tags'));
      expect(find.byType(EditTagsScreen), findsOneWidget);
    });

    testWidgets('a failed delete says so', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      })..refuseCommand = (_) => const VelvetException('storage', 'full');
      await _pump(tester, engine);
      await open(tester);
      await _tap(tester, find.byTooltip('Delete errand'));
      await _tap(tester, find.text('Remove'));
      expect(find.text("Couldn't delete the tag"), findsOneWidget);
    });
  });

  group('Edit tags over an open task', () {
    /// Buy's page with an unsaved title, a new tag and one taken off; then
    /// Edit tags from the picker.
    Future<_TagEngine> open(WidgetTester tester) async {
      final engine = _TagEngine({
        'Buy': ['errand', 'home'],
        'Post': ['errand', 'town'],
      });
      await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await tester.enterText(find.byType(TextField).first, 'Buy milk');
      await _tap(tester, find.byTooltip('Remove tag home'));
      await _tap(tester, find.text('Add tags'));
      await _type(tester, 'new');
      await _enter(tester);
      await _tap(tester, find.text('Edit tags'));
      expect(find.byType(EditTagsScreen), findsOneWidget);
      return engine;
    }

    testWidgets('the edits are saved, so a tag just made is listed', (
      tester,
    ) async {
      final engine = await open(tester);
      expect(engine.patches.single.title, 'Buy milk');
      expect(find.byTooltip('Rename new'), findsOneWidget);
      await _back(tester);
      expect(find.text('Buy milk'), findsOneWidget);
      await _back(tester);
      expect(engine.patches, hasLength(1));
      expect(engine.byTask['Buy'], ['errand', 'new']);
    });

    testWidgets('a rename shows on the page and is not undone by leaving', (
      tester,
    ) async {
      final engine = await open(tester);
      await _rename(tester, 'errand', 'shop');
      await _back(tester);
      expect(_chip('shop'), findsOneWidget);
      expect(_chip('errand'), findsNothing);
      await _back(tester);
      expect(engine.patches, hasLength(1));
      expect(engine.byTask['Buy'], ['new', 'shop']);
    });

    testWidgets('Undo of a rename, with the new name taken off since', (
      tester,
    ) async {
      final engine = await open(tester);
      await _rename(tester, 'errand', 'shop');
      await _back(tester);
      await _tap(tester, find.byTooltip('Remove tag shop'));
      await _tap(tester, find.text('Undo'));
      expect(_chip('shop'), findsNothing);
      expect(_chip('errand'), findsNothing);
      await _back(tester);
      expect(engine.patches.last.removeTags, ['errand']);
      expect(engine.byTask['Buy'], ['new']);
    });

    testWidgets('Undo of a rename, with the new name added since', (
      tester,
    ) async {
      final engine = await open(tester);
      await _rename(tester, 'town', 'city');
      await _back(tester);
      await _tap(tester, find.text('Add tags'));
      await _tap(tester, _row('city'));
      await _back(tester);
      await _tap(tester, find.text('Undo'));
      expect(_chip('city'), findsNothing);
      expect(_chip('town'), findsOneWidget);
      await _back(tester);
      expect(engine.patches.last.addTags, ['town']);
      expect(engine.tagsResult.map((t) => t.name), isNot(contains('city')));
    });

    testWidgets('a merge, a delete and its Undo', (tester) async {
      final engine = await open(tester);
      await _rename(tester, 'errand', 'town');
      await _tap(tester, find.text('Merge'));
      await _tap(tester, find.byTooltip('Delete new'));
      await _tap(tester, find.text('Remove'));
      await _back(tester);
      expect(_chip('town'), findsOneWidget);
      expect(_chip('new'), findsNothing);
      await _tap(tester, find.text('Undo'));
      expect(_chip('new'), findsOneWidget);
      await _back(tester);
      expect(engine.patches, hasLength(1));
      expect(engine.byTask['Buy'], ['new', 'town']);
    });

    testWidgets('a merge that waited keeps the tag it gives the task', (
      tester,
    ) async {
      final engine = await open(tester);
      await _rename(tester, 'errand', 'town');
      final gate = engine.execGate = Completer<void>();
      await _tap(tester, find.text('Merge'));
      await _tap(tester, find.text('Cancel'));
      await _back(tester);
      await _tap(tester, find.byTooltip('Remove tag errand'));
      engine.execGate = null;
      gate.complete();
      await tester.pumpAndSettle();
      // Only errand was taken off.
      expect(_chip('town'), findsOneWidget);
      // And it still is once the merge is undone.
      await _tap(tester, find.text('Undo'));
      expect(_chip('town'), findsNothing);
      expect(_chip('errand'), findsNothing);
      await _back(tester);
      expect(engine.byTask['Buy'], ['new']);
    });

    for (final kind in ['storage', 'invalid_input']) {
      testWidgets('a save that failed ($kind) and then worked is forgotten', (
        tester,
      ) async {
        final engine = _TagEngine({
          'Buy': ['errand'],
        });
        await _pump(tester, engine);
        await _tap(tester, find.text('Buy'));
        await _tap(tester, find.widgetWithText(ChoiceChip, 'High'));
        engine.refuseCommand = (_) => VelvetException(kind, 'no');
        await _back(tester);
        engine.refuseCommand = null;
        await _tap(tester, find.text('Add tags'));
        await _tap(tester, find.text('Edit tags'));
        await _back(tester);
        // Something else saved, then the draft that failed once again.
        await _tap(tester, find.widgetWithText(ChoiceChip, 'Low'));
        await _away(tester);
        await _tap(tester, find.widgetWithText(ChoiceChip, 'High'));
        ScaffoldMessenger.of(
          tester.element(find.byType(TaskDetailScreen)),
        ).clearSnackBars();
        await _back(tester);
        expect(find.textContaining("weren't saved"), findsNothing);
        expect(
          [for (final p in engine.patches) p.priority],
          [
            for (final p in ['H', 'H', 'L', 'H']) PatchPriority.set_(p),
          ],
        );
      });
    }

    testWidgets('a refused save stays on the page', (tester) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
      })..refuseCommand = (_) => const VelvetException('storage', 'full');
      await _pump(tester, engine);
      await _tap(tester, find.text('Buy'));
      await _tap(tester, find.byTooltip('Remove tag errand'));
      await _tap(tester, find.text('Add tags'));
      await _tap(tester, find.text('Edit tags'));
      expect(find.byType(EditTagsScreen), findsNothing);
      expect(find.byType(TaskDetailScreen), findsOneWidget);
    });
  });

  group('the search filters', () {
    Future<void> tick(WidgetTester tester, String chip, String option) async {
      await _tap(tester, find.byTooltip(chip));
      await _tap(tester, find.widgetWithText(CheckboxListTile, option));
      await _back(tester);
    }

    testWidgets('priorities, any of several, by their value', (tester) async {
      final engine = _TagEngine({'Buy': []})
        ..ownPrioritiesResult = ['High', 'later'];
      await _pump(tester, engine);
      await _tap(tester, find.byTooltip('Search'));
      expect(engine.queries, isEmpty);
      await _tap(tester, find.byTooltip('Priority'));
      expect(
        [
          for (final w in tester.widgetList<CheckboxListTile>(
            find.byType(CheckboxListTile),
          ))
            (w.title! as Text).data,
        ],
        [
          'Any priority',
          'High',
          'Medium',
          'Low',
          'High',
          'later',
          'No priority',
        ],
      );
      await _tap(tester, find.widgetWithText(CheckboxListTile, 'High').first);
      // Results with an empty box.
      expect(engine.queries.last.text, '');
      expect(engine.queries.last.priorities, ['H']);
      final own = find.widgetWithText(CheckboxListTile, 'High').last;
      expect(tester.widget<CheckboxListTile>(own).value, isFalse);
      await _tap(tester, own);
      await _tap(tester, find.widgetWithText(CheckboxListTile, 'No priority'));
      expect(engine.queries.last.priorities, ['H', 'High', null]);
      await _back(tester);
      expect(find.text('3 priorities'), findsOneWidget);
      final asked = engine.queries.length;
      await tick(tester, 'Priority', 'Any priority');
      expect(engine.queries, hasLength(asked));
      expect(find.text('No tasks match'), findsNothing);
    });

    testWidgets('a tag is read out as one', (tester) async {
      final semantics = tester.ensureSemantics();
      final engine = _TagEngine({
        'Buy': ['errand'],
      });
      await _pump(tester, engine);
      await _tap(tester, find.byTooltip('Search'));
      await _tap(tester, find.byTooltip('Tags'));
      Finder read(Finder of) => find.descendant(
        of: of,
        matching: find.bySemanticsLabel(RegExp('^Tag errand')),
        matchRoot: true,
      );
      expect(read(_row('errand')), findsOneWidget);
      await _tap(tester, _row('errand'));
      await _back(tester);
      expect(read(find.widgetWithText(FilterChip, '#errand')), findsOneWidget);
      semantics.dispose();
    });

    testWidgets('tags, those of completed tasks when they are searched', (
      tester,
    ) async {
      final engine = _TagEngine(
        {
          'Buy': ['errand', 'home'],
          'Old': ['garden'],
        },
        done: ['Old'],
      );
      await _pump(tester, engine);
      await _tap(tester, find.byTooltip('Search'));
      await tick(tester, 'Tags', '#errand');
      expect(find.text('#errand'), findsWidgets);
      await tick(tester, 'Tags', '#home');
      expect(engine.queries.last.tags, ['errand', 'home']);
      expect(find.text('2 tags'), findsOneWidget);
      await _tap(tester, find.byTooltip('Tags'));
      expect(find.text('#garden'), findsNothing);
      await _back(tester);
      await _tap(tester, find.byTooltip('Status'));
      await _tap(tester, find.text('Both'));
      await _tap(tester, find.byTooltip('Tags'));
      expect(find.widgetWithText(CheckboxListTile, '#garden'), findsOneWidget);
    });

    /// Search filtered by [tags], then Buy's page and Edit tags over it.
    Future<_TagEngine> under(WidgetTester tester, List<String> tags) async {
      final engine = _TagEngine({
        'Buy': ['errand'],
        'Post': ['town'],
      });
      await _pump(tester, engine);
      await _tap(tester, find.byTooltip('Search'));
      for (final t in tags) {
        await tick(tester, 'Tags', '#$t');
      }
      await _tap(tester, find.text('Buy'));
      await _tap(tester, find.text('Add tags'));
      await _tap(tester, find.text('Edit tags'));
      return engine;
    }

    testWidgets('follow a rename and its Undo', (tester) async {
      final engine = await under(tester, ['errand']);
      await _rename(tester, 'errand', 'shop');
      expect(engine.queries.last.tags, ['shop']);
      await _tap(tester, find.text('Undo'));
      expect(engine.queries.last.tags, ['errand']);
    });

    testWidgets('follow a delete and its Undo', (tester) async {
      final engine = await under(tester, ['errand']);
      final asked = engine.queries.length;
      await _tap(tester, find.byTooltip('Delete errand'));
      await _tap(tester, find.text('Remove'));
      await _tap(tester, find.text('Undo'));
      expect(engine.queries.length, greaterThan(asked));
      expect(engine.queries.last.tags, ['errand']);
      await _tap(tester, find.byTooltip('Delete errand'));
      await _tap(tester, find.text('Remove'));
      await _back(tester);
      await _back(tester);
      expect(find.text('Any tag'), findsOneWidget);
      expect(find.text('Buy'), findsNothing);
    });

    testWidgets('follow a merge and its Undo', (tester) async {
      final engine = await under(tester, ['errand', 'town']);
      await _rename(tester, 'errand', 'town');
      await _tap(tester, find.text('Merge'));
      expect(engine.queries.last.tags, ['town']);
      await _tap(tester, find.text('Undo'));
      expect(engine.queries.last.tags, unorderedEquals(['errand', 'town']));
    });
  });
}
