import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/ui/home/list_page.dart';
import 'package:prio/src/ui/home/task_row.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

void main() {
  testWidgets('a_long_list_builds_only_the_rows_on_screen', (tester) async {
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

  testWidgets('a_short_list_keeps_the_draggable_card', (tester) async {
    final mine = summary('My Tasks', open: 3);
    final engine = FakeEngineApi()
      ..listsResult = [mine]
      ..views[mine.key] = view(
        mine,
        open: [for (var i = 0; i < 3; i++) node(item('T$i', id: 't$i'))],
      );
    await pumpPrio(tester, engine);
    expect(lazyListRows, greaterThan(3));
    expect(find.byType(ListView), findsWidgets);
  });
}
