import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

/// Phone surface: 412x915 dp at the Pixel's 2.625 device pixel ratio.
const goldenSize = Size(412, 915);
const goldenDpr = 2.625;

/// Loads Roboto from the Flutter SDK's bundled material fonts, so goldens show
/// real text instead of Ahem boxes. Also loads the icon font and hides the debug banner.
Future<void> loadGoldenFonts() async {
  final root = Platform.environment['FLUTTER_ROOT'];
  if (root == null || root.isEmpty) {
    throw StateError(
      'FLUTTER_ROOT is not set; run the goldens through `flutter test`.',
    );
  }
  final dir = '$root/bin/cache/artifacts/material_fonts';
  final loader = FontLoader('Roboto');
  for (final f in ['light', 'regular', 'medium', 'bold']) {
    final bytes = await File('$dir/roboto-$f.ttf').readAsBytes();
    loader.addFont(Future.value(ByteData.sublistView(bytes)));
  }
  await loader.load();
  // flutter_test does not load the icon font either; without it every icon is
  // a box.
  final icons = FontLoader('MaterialIcons');
  final bytes = await File('$dir/materialicons-regular.otf').readAsBytes();
  icons.addFont(Future.value(ByteData.sublistView(bytes)));
  await icons.load();
  // The debug ribbon would otherwise sit over every golden.
  WidgetsApp.debugAllowBannerOverride = false;
}

/// Registers a light and a dark golden test named `<name>_light` /
/// `<name>_dark`. [engine] builds a fresh scripted engine; [drive] opens the
/// screen to capture.
void goldenTest(
  String name,
  FakeEngineApi Function() engine, {
  Future<void> Function(WidgetTester tester)? drive,
  DeviceMode mode = DeviceMode.local,
  AccountRecord? account,
  bool signedIn = true,
  SyncStatus? status,

  /// The system's font size setting.
  double textScale = 1,
}) {
  for (final theme in [ThemeChoice.light, ThemeChoice.dark]) {
    testWidgets('${name}_${theme.name}', (tester) async {
      tester.view.physicalSize = goldenSize * goldenDpr;
      tester.view.devicePixelRatio = goldenDpr;
      addTearDown(tester.view.reset);
      tester.platformDispatcher.textScaleFactorTestValue = textScale;
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      // Flutter's tests draw shadows as hard black outlines (the FAB's looked
      // like a thick ring); draw them as they are on a device. The binding
      // checks this is back to its default when the test ends.
      debugDisableShadows = false;
      try {
        await pumpVelvet(
          tester,
          engine(),
          mode: mode,
          theme: theme,
          account: account,
          signedIn: signedIn,
          status: status,
        );
        await tester.pumpAndSettle();
        if (drive != null) await drive(tester);
        await tester.pumpAndSettle();
        await expectLater(
          find.byType(MaterialApp).first,
          matchesGoldenFile('${name}_${theme.name}.png'),
        );
      } finally {
        debugDisableShadows = true;
      }
    });
  }
}

Future<void> tapText(WidgetTester tester, String text) async {
  await tester.tap(find.text(text).first);
  await tester.pumpAndSettle();
}

Future<void> tapTip(WidgetTester tester, String tip) async {
  await tester.tap(find.byTooltip(tip).first);
  await tester.pumpAndSettle();
}

const daily = RepeatRuleDto(
  freq: FreqDto.daily,
  interval: 1,
  weekdays: [],
  end: RepeatEndDto.never(),
);

TaskItemDto withParent(TaskItemDto t, String parent) => TaskItemDto(
  id: t.id,
  title: t.title,
  details: t.details,
  list: t.list,
  parent: parent,
  when: t.when,
  overdue: t.overdue,
  deadline: t.deadline,
  starred: t.starred,
  priority: t.priority,
  tags: t.tags,
  completed: t.completed,
  completedAt: t.completedAt,
  repeat: t.repeat,
  next: t.next,
);

/// An agenda row of [t], from My Tasks.
AgendaRowDto agendaRow(
  TaskItemDto t, {
  required String day,
  AgendaKindDto kind = AgendaKindDto.date,
}) => AgendaRowDto(
  kind: kind,
  day: day,
  task: t,
  list: t.list,
  listName: 'My Tasks',
  hasSubtasks: false,
  openSubtasks: 0,
);

int utcMs(int d, int h, int m) =>
    DateTime.utc(2026, 12, d, h, m).millisecondsSinceEpoch;

/// Two lists with one of every chip type on My Tasks, a subtask, and
/// completed tasks. Also registers each task for the detail screen.
FakeEngineApi richEngine() {
  final mine = summary('My Tasks', open: 8);
  final errands = summary('Errands', open: 1);
  final milk = item('Buy milk', id: 'milk');
  final oat = withParent(item('Oat milk', id: 'oat'), 'milk');
  final open = [
    node(milk, [oat]),
    node(
      item('Pay rent', id: 'rent', when: const WhenDto.allDay('2026-12-04')),
    ),
    node(
      item('Dentist', id: 'dentist', when: const WhenDto.allDay('2026-12-09')),
    ),
    node(
      item('Call mum', id: 'mum', when: WhenDto.at(utcMs(4, 14, 18)), nag: 15),
    ),
    node(
      item(
        'Water plants',
        id: 'plants',
        when: const WhenDto.allDay('2026-12-04'),
        repeat: daily,
      ),
    ),
    node(item('Submit report', id: 'report', deadline: '2026-12-04')),
    node(
      item(
        'File taxes',
        id: 'taxes',
        when: const WhenDto.allDay('2026-12-01'),
        overdue: true,
      ),
    ),
    node(item('Book flights', id: 'flights', starred: true)),
  ];
  final completed = [
    item(
      'Renew passport',
      id: 'passport',
      completed: true,
      completedAt: utcMs(3, 12, 0),
    ),
    item(
      'Take out bins',
      id: 'bins',
      completed: true,
      completedAt: utcMs(3, 8, 0),
      repeat: daily,
      next: const WhenDto.allDay('2026-12-09'),
    ),
  ];
  final engine = FakeEngineApi()
    ..listsResult = [mine, errands]
    ..views[mine.key] = view(mine, open: open, completed: completed)
    ..views[errands.key] = view(
      errands,
      open: [node(item('Post parcel', id: 'parcel', list: errands.key))],
    )
    ..starredResult = [open.last.task]
    ..agendaResult = AgendaViewDto(
      days: [
        AgendaDayDto(
          heading: const HeadingDto.past(),
          rows: [agendaRow(open[6].task, day: '2026-12-01')],
        ),
        AgendaDayDto(
          heading: const HeadingDto.today(),
          rows: [
            agendaRow(open[1].task, day: '2026-12-04'),
            agendaRow(open[4].task, day: '2026-12-04'),
            agendaRow(
              open[5].task,
              day: '2026-12-04',
              kind: AgendaKindDto.deadline,
            ),
            agendaRow(open[3].task, day: '2026-12-04'),
          ],
        ),
        AgendaDayDto(
          heading: const HeadingDto.on_('2026-12-09'),
          rows: [agendaRow(open[2].task, day: '2026-12-09')],
        ),
      ],
    )
    ..searchResult = SearchResultDto(
      groups: [
        SearchGroupDto(
          list: mine,
          count: 3,
          open: [
            SearchHitDto(task: milk, hasSubtasks: false, openSubtasks: 0),
            SearchHitDto(
              task: oat,
              parentTitle: milk.title,
              hasSubtasks: false,
              openSubtasks: 0,
            ),
          ],
          completed: [
            SearchHitDto(
              task: completed.first,
              hasSubtasks: false,
              openSubtasks: 0,
            ),
          ],
        ),
      ],
      moreInCompleted: false,
      moreInDetails: false,
    );
  for (final n in open) {
    engine.tasks[n.task.id] = n.task;
    for (final s in n.subtasks) {
      engine.tasks[s.id] = s;
    }
  }
  for (final t in completed) {
    engine.tasks[t.id] = t;
  }
  return engine;
}

/// My Tasks sorted by priority, with each priority, one of the user's own and
/// tags: alone, many, and a very long one.
FakeEngineApi priorityEngine() {
  final mine = ListSummaryDto(
    key: const ListKeyDto.myTasks(),
    name: 'My Tasks',
    sort: SortModeDto.priority,
    openCount: 7,
  );
  HeadingDto p([String? v]) => HeadingDto.priority(v);
  final open = [
    node(
      item(
        'Renew passport',
        id: 'passport',
        when: const WhenDto.allDay('2026-12-01'),
        overdue: true,
        deadline: '2026-12-11',
        priority: 'H',
        tags: const ['errand', 'paperwork', 'town'],
      ),
      const [],
      p('H'),
    ),
    node(
      item(
        'Call the landlord about the heating before the weekend',
        id: 'landlord',
        starred: true,
        priority: 'H',
      ),
    ),
    node(
      item('Plan the trip', id: 'trip', priority: 'M', tags: const ['phone']),
      [
        withParent(
          item('Compare train and flight prices', id: 'train', priority: 'L'),
          'trip',
        ),
      ],
      p('M'),
    ),
    node(
      item(
        'Clean out the garage',
        id: 'garage',
        priority: 'later',
        tags: const [
          'a-very-long-tag-from-taskwarrior-that-is-wider-than-the-screen',
        ],
      ),
      const [],
      p('later'),
    ),
    node(
      item('Buy stamps', id: 'stamps', tags: const ['errand', 'town']),
      const [],
      p(),
    ),
  ];
  final engine = FakeEngineApi()
    ..listsResult = [mine, summary('Errands')]
    ..views[mine.key] = view(mine, open: open)
    ..tagsResult = const [
      TagSummaryDto(name: 'errand', openCount: 2, totalCount: 12),
      TagSummaryDto(name: 'garden', openCount: 0, totalCount: 4),
      TagSummaryDto(name: 'Garden-shed', openCount: 1, totalCount: 1),
      TagSummaryDto(name: 'paperwork', openCount: 1, totalCount: 3),
      TagSummaryDto(name: 'phone', openCount: 1, totalCount: 7),
      TagSummaryDto(name: 'town', openCount: 2, totalCount: 2),
    ]
    ..ownPrioritiesResult = const ['later']
    ..searchResult = SearchResultDto(
      groups: [
        SearchGroupDto(
          list: mine,
          count: 2,
          open: [
            for (final n in [open.first, open.last])
              SearchHitDto(task: n.task, hasSubtasks: false, openSubtasks: 0),
          ],
          completed: const [],
        ),
      ],
      moreInCompleted: false,
      moreInDetails: false,
    );
  for (final n in open) {
    engine.tasks[n.task.id] = n.task;
  }
  return engine;
}

/// A task with a time, a deadline and a subtask, for the detail screen.
FakeEngineApi detailEngine() {
  final mine = summary('My Tasks', open: 1);
  final t = TaskItemDto(
    id: 'x',
    title: 'Plan trip',
    details: 'Book the hotel and check train times.',
    list: mine.key,
    when: WhenDto.at(utcMs(5, 9, 30)),
    overdue: false,
    deadline: '2026-12-08',
    starred: true,
    tags: const [],
    completed: false,
  );
  final sub = withParent(item('Book hotel', id: 'x1'), 'x');
  final engine = FakeEngineApi()
    ..listsResult = [mine, summary('Errands')]
    ..views[mine.key] = view(
      mine,
      open: [
        node(t, [sub]),
      ],
    );
  engine.tasks['x'] = t;
  engine.tasks['x1'] = sub;
  return engine;
}

FakeEngineApi emptyEngine() {
  final mine = summary('My Tasks');
  return FakeEngineApi()
    ..listsResult = [mine]
    ..views[mine.key] = view(mine);
}
