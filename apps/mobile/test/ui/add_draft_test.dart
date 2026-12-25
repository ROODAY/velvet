import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/scope.dart';
import 'package:velvet/src/ui/task/task_detail_screen.dart';
import 'package:velvet/src/widgets/widget_open.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

const _errands = ListKeyDto.named('Errands');

FakeEngineApi _engine({bool errands = true}) {
  final mine = summary('My Tasks', open: 1);
  final other = summary('Errands');
  final milk = item('Buy milk', id: 'a');
  return FakeEngineApi()
    ..listsResult = [mine, if (errands) other]
    ..views[mine.key] = view(mine, open: [node(milk)])
    ..views[other.key] = view(other)
    ..tasks['a'] = milk;
}

/// What a draft is stored as.
Future<Object?> _stored() async =>
    (await SharedPreferences.getInstance()).get('addDraft');

const _toBackground = [
  AppLifecycleState.inactive,
  AppLifecycleState.hidden,
  AppLifecycleState.paused,
];
const _toForeground = [
  AppLifecycleState.hidden,
  AppLifecycleState.inactive,
  AppLifecycleState.resumed,
];

void _states(WidgetTester tester, List<AppLifecycleState> states) =>
    states.forEach(tester.binding.handleAppLifecycleStateChanged);

/// The app is left and opened again, still running.
Future<void> _leaveAndReturn(WidgetTester tester) async {
  _states(tester, _toBackground);
  _states(tester, _toForeground);
  await tester.pumpAndSettle();
}

Finder _title([String text = 'New task']) =>
    find.widgetWithText(TextField, text);

Future<void> _tap(WidgetTester tester, Finder f) async {
  await tester.tap(f);
  await tester.pumpAndSettle();
}

Future<void> _type(WidgetTester tester, String title) async {
  await _tap(tester, find.byTooltip('Create new task'));
  await tester.enterText(_title(), title);
  await tester.pump();
}

/// The app starts anew with what the last run stored.
Future<TestApp> _restart(
  WidgetTester tester,
  FakeEngineApi engine, {
  GlobalKey<NavigatorState>? key,
}) async {
  final draft = await _stored();
  // Whether a sheet is open is kept outside the app: a new process has none.
  await _closeSheet(tester);
  await tester.pumpWidget(const SizedBox());
  return pumpVelvet(
    tester,
    engine,
    navigatorKey: key,
    prefs: {'addDraft': ?draft},
  );
}

Future<void> _closeSheet(WidgetTester tester) async {
  if (find.text('Save').evaluate().isEmpty) return;
  Navigator.of(tester.element(find.text('Save'))).pop();
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('everything typed is there at the next start', (tester) async {
    await pumpVelvet(tester, _engine(), prefs: {'lastList': 'starred'});
    await _type(tester, 'Call mum');
    await _tap(tester, find.byTooltip('Add details'));
    await tester.enterText(_title('Add details'), 'About\nthe trip');
    await _tap(tester, find.text('My Tasks').last);
    await _tap(tester, find.text('Errands').last);
    await _tap(tester, find.byTooltip('Set priority'));
    await _tap(tester, find.text('High'));
    await _tap(tester, find.byTooltip('Set date/time'));
    await _tap(tester, find.text('Repeat'));
    await _tap(tester, find.text('Done'));
    await _tap(tester, find.text('Keep reminding'));
    await _tap(tester, find.text('Done'));
    _states(tester, _toBackground);
    _states(tester, _toForeground);

    final engine = _engine();
    await _restart(tester, engine);
    expect(engine.commands, isEmpty);
    expect(_title('Call mum'), findsOneWidget);
    await _tap(tester, find.text('Save'));
    final t = (engine.commands.single as CommandDto_AddTask).field0;
    expect((t.title, t.details), ('Call mum', 'About\nthe trip'));
    expect((t.list, t.starred, t.priority), (_errands, true, 'H'));
    expect(t.when, const WhenDto.allDay('2026-12-04'));
    expect(t.repeat!.freq, FreqDto.weekly);
    expect(t.repeat!.weekdays, [WeekdayDto.fri]);
    expect(t.nag, 15);
    // Saved, it doesn't come back.
    expect(await _stored(), isNull);
  });

  testWidgets('returning to the running app changes nothing', (tester) async {
    final app = await pumpVelvet(tester, _engine());
    await _type(tester, 'Call mum');
    await _leaveAndReturn(tester);
    await _leaveAndReturn(tester);
    expect(find.text('Save'), findsOneWidget);
    await tester.enterText(_title('Call mum'), 'Call dad');
    await _leaveAndReturn(tester);
    expect(_title('Call dad'), findsOneWidget);
    expect(app.engine.commands, isEmpty);
    expect(await _stored(), contains('Call dad'));
    await _closeSheet(tester);
  });

  testWidgets('a draft emptied, discarded or saved is gone', (tester) async {
    await pumpVelvet(tester, _engine());
    await _type(tester, 'One');
    await _leaveAndReturn(tester);
    expect(await _stored(), isNotNull);
    // Emptied, and closed without a question.
    await tester.enterText(_title('One'), '');
    await tester.pump();
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Save'), findsNothing);
    expect(await _stored(), isNull);

    // Discarded, and the app left while the sheet slides away.
    await _type(tester, 'Two');
    await _leaveAndReturn(tester);
    expect(await _stored(), isNotNull);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Discard'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 20));
    await _leaveAndReturn(tester);
    expect(await _stored(), isNull);

    // Saved, the same.
    await _type(tester, 'Three');
    await _leaveAndReturn(tester);
    expect(await _stored(), isNotNull);
    await tester.tap(find.text('Save'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 20));
    await _leaveAndReturn(tester);
    expect(await _stored(), isNull);
  });

  testWidgets('an empty sheet keeps nothing', (tester) async {
    await pumpVelvet(tester, _engine());
    await _tap(tester, find.byTooltip('Create new task'));
    await _leaveAndReturn(tester);
    expect(await _stored(), isNull);
    await _closeSheet(tester);
  });

  testWidgets('its list deleted since, it goes to My Tasks', (tester) async {
    await pumpVelvet(tester, _engine(), prefs: {'lastList': 'list:Errands'});
    await _type(tester, 'Stamps');
    await _leaveAndReturn(tester);
    final engine = _engine(errands: false);
    await _restart(tester, engine);
    await _tap(tester, find.text('Save'));
    final t = (engine.commands.single as CommandDto_AddTask).field0;
    expect((t.title, t.list), ('Stamps', const ListKeyDto.myTasks()));
  });

  testWidgets('not on the welcome screen', (tester) async {
    await pumpVelvet(tester, _engine());
    await _type(tester, 'Stamps');
    await _leaveAndReturn(tester);
    final draft = await _stored();
    await _closeSheet(tester);
    expect(draft, isNotNull);
    await tester.pumpWidget(const SizedBox());
    await pumpVelvet(
      tester,
      _engine(),
      mode: DeviceMode.welcome,
      prefs: {'addDraft': draft!},
    );
    expect(find.text('Save'), findsNothing);
  });

  testWidgets('a draft that cannot be read is ignored', (tester) async {
    for (final bad in <Object>[
      '{"title":1}',
      'x',
      '{"title":"T","details":"","starred":false,"when":"soon"}',
    ]) {
      await pumpVelvet(tester, _engine(), prefs: {'addDraft': bad});
      expect(find.text('Save'), findsNothing);
      await _tap(tester, find.byTooltip('Create new task'));
      expect(_title(), findsOneWidget);
      await _closeSheet(tester);
      await tester.pumpWidget(const SizedBox());
    }
  });

  group('started from a widget with a draft', () {
    Future<FakeEngineApi> start(WidgetTester tester, WidgetOpen open) async {
      await pumpVelvet(tester, _engine());
      await _type(tester, 'Stamps');
      await _leaveAndReturn(tester);
      final engine = _engine();
      final key = GlobalKey<NavigatorState>();
      await _restart(tester, engine, key: key);
      unawaited(const TaskActions().openFromWidget(key.currentContext!, open));
      await tester.pumpAndSettle();
      return engine;
    }

    testWidgets('its + shows the draft, once', (tester) async {
      await start(tester, const OpenAdd(list: _errands, pickList: false));
      expect(find.text('Save'), findsOneWidget);
      expect(_title('Stamps'), findsOneWidget);
      await _closeSheet(tester);
    });

    // A notification does the same.
    testWidgets('a row shows the task, the draft under it', (tester) async {
      await start(tester, const OpenTask('a'));
      expect(find.byType(TaskDetailScreen), findsOneWidget);
      expect(find.text('Save').hitTestable(), findsNothing);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(TaskDetailScreen), findsNothing);
      expect(_title('Stamps').hitTestable(), findsOneWidget);
      await _closeSheet(tester);
    });
  });

  group('a subtask', () {
    Future<void> typeSubtask(WidgetTester tester, {Key? key}) async {
      await pumpVelvet(
        tester,
        _engine(),
        navigatorKey: key as GlobalKey<NavigatorState>?,
      );
      await _tap(tester, find.text('Buy milk'));
      await _tap(tester, find.text('Add subtasks'));
      await tester.enterText(_title(), 'Oat');
      await tester.pump();
      await _leaveAndReturn(tester);
    }

    testWidgets('stays one of its task', (tester) async {
      await typeSubtask(tester);
      final engine = _engine();
      await _restart(tester, engine);
      await _tap(tester, find.text('Save'));
      final t = (engine.commands.single as CommandDto_AddTask).field0;
      expect((t.title, t.parent), ('Oat', 'a'));
    });

    testWidgets('its task deleted since, it is one of its own', (tester) async {
      await typeSubtask(tester);
      final engine = _engine()..tasks.clear();
      await _restart(tester, engine);
      await _tap(tester, find.text('Save'));
      final t = (engine.commands.single as CommandDto_AddTask).field0;
      expect((t.title, t.parent), ('Oat', null));
    });

    testWidgets('a widget + that closes its task keeps it', (tester) async {
      final key = GlobalKey<NavigatorState>();
      await typeSubtask(tester, key: key);
      unawaited(
        const TaskActions().openFromWidget(
          key.currentContext!,
          const OpenAdd(list: _errands, pickList: false),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(TaskDetailScreen), findsNothing);
      expect(_title('Oat'), findsOneWidget);
      await _closeSheet(tester);
    });
  });
}
