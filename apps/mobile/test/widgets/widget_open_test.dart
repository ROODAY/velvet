import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/ui/scope.dart';
import 'package:velvet/src/ui/task/task_detail_screen.dart';
import 'package:velvet/src/widgets/widget_open.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

const _add = OpenAdd(list: ListKeyDto.myTasks(), pickList: false);

void main() {
  /// The app with task `a` open, then a tap on a widget.
  Future<void> tapWithTaskOpen(
    WidgetTester tester,
    List<WidgetOpen> taps,
  ) async {
    final mine = summary('My Tasks', open: 2);
    final a = item('Buy milk', id: 'a');
    final b = item('Call mum', id: 'b');
    final engine = FakeEngineApi()
      ..listsResult = [mine]
      ..views[mine.key] = view(mine, open: [node(a), node(b)])
      ..tasks['a'] = a
      ..tasks['b'] = b;
    final key = GlobalKey<NavigatorState>();
    await pumpVelvet(tester, engine, navigatorKey: key);
    unawaited(GoRouter.of(key.currentContext!).push('/task/a'));
    await tester.pumpAndSettle();
    expect(find.byType(TaskDetailScreen), findsOneWidget);
    for (final t in taps) {
      unawaited(const TaskActions().openFromWidget(key.currentContext!, t));
    }
    await tester.pumpAndSettle();
  }

  /// Whether a sheet is open is kept outside the app: the next test needs it
  /// closed.
  Future<void> closeSheet(WidgetTester tester) async {
    Navigator.of(tester.element(find.text('Save'))).pop();
    await tester.pumpAndSettle();
    expect(find.text('Save'), findsNothing);
  }

  testWidgets('add_sheet_shows_over_an_open_task', (tester) async {
    await tapWithTaskOpen(tester, [_add]);
    expect(find.byType(TaskDetailScreen), findsNothing);
    expect(find.text('Save'), findsOneWidget);
    await closeSheet(tester);
  });

  testWidgets('two_taps_open_one_sheet', (tester) async {
    await tapWithTaskOpen(tester, [_add, _add]);
    expect(find.text('Save'), findsOneWidget);
    await closeSheet(tester);
  });

  testWidgets('a_task_replaces_the_open_one', (tester) async {
    await tapWithTaskOpen(tester, [const OpenTask('b')]);
    expect(find.byType(TaskDetailScreen), findsOneWidget);
    expect(
      tester.widget<TaskDetailScreen>(find.byType(TaskDetailScreen)).id,
      'b',
    );
  });
}
