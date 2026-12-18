import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/reminders/mark_completed.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/ui/common/undo_snackbar.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

FakeEngineApi _engine() {
  final mine = summary('My Tasks', open: 1);
  return FakeEngineApi()
    ..listsResult = [mine]
    ..views[mine.key] = view(mine, open: [node(item('Buy milk', id: 'a'))]);
}

ScaffoldMessengerState _messenger(WidgetTester tester) =>
    ScaffoldMessenger.of(tester.element(find.byType(Scaffold).first));

void main() {
  testWidgets('completes the task, refreshes and ends an older Undo', (
    tester,
  ) async {
    final engine = _engine();
    final app = await pumpVelvet(tester, engine);
    showUndoSnackbar(_messenger(tester), 'Task deleted', () {});
    await tester.pumpAndSettle();
    expect(find.text('Undo'), findsOneWidget);

    // What the list holds afterwards.
    final mine = summary('My Tasks', open: 0);
    engine
      ..listsResult = [mine]
      ..views[mine.key] = view(mine);
    await markCompleted('a', engine: engine, sync: app.sync, views: app.views);
    await tester.pumpAndSettle();
    expect(engine.commands, [const CommandDto.complete(id: 'a')]);
    expect(find.text('Undo'), findsNothing);
    expect(find.text('Buy milk'), findsNothing);
  });

  testWidgets('news waits until the Undo is gone', (tester) async {
    await pumpVelvet(tester, _engine());
    final m = _messenger(tester);
    showUndoSnackbar(m, 'Task deleted', () {});
    await tester.pumpAndSettle();
    final shown = showNoteAfterUndo(m, 'News');
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Undo'), findsOneWidget);
    expect(find.text('News'), findsNothing);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
    await shown;
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Undo'), findsNothing);
    expect(find.text('News'), findsOneWidget);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
  });

  testWidgets('news shows at once with no Undo up', (tester) async {
    await pumpVelvet(tester, _engine());
    await showNoteAfterUndo(_messenger(tester), 'News');
    await tester.pump();
    expect(find.text('News'), findsOneWidget);
    await tester.pump(const Duration(seconds: 5));
    await tester.pumpAndSettle();
  });
}
