// Phone screenshots for the README and the website, written to docs/images/
// at the repository root. Synthetic tasks only: the same demo set as the web
// capture (apps/web/e2e/marketing.capture.ts). Generated on Windows like the
// other goldens; from apps/mobile:
//
//   flutter test --tags marketing --update-goldens
//
// Tagged `golden` too, so CI (which excludes golden) never runs it.
@Tags(['golden', 'marketing'])
library;

import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';
import 'golden_support.dart';

const _out = '../../../../docs/images';

TaskItemDto _withDetails(TaskItemDto t, String details) => TaskItemDto(
  id: t.id,
  title: t.title,
  details: details,
  list: t.list,
  parent: t.parent,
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

/// "Today" is Friday 2026-12-04 (the golden clock).
FakeEngineApi marketingEngine() {
  final mine = summary('My Tasks', open: 7);
  final work = summary('Work', open: 3);
  final groceries = summary('Groceries', open: 4);
  final weekly = RepeatRuleDto(
    freq: FreqDto.weekly,
    interval: 1,
    weekdays: const [WeekdayDto.sun],
    end: const RepeatEndDto.never(),
  );
  final trip = _withDetails(
    item('Plan the trip to Lisbon', id: 'trip'),
    'Flights, a place to stay, a day in Sintra',
  );
  final open = [
    node(
      item(
        'Call the plumber',
        id: 'plumber',
        when: WhenDto.at(utcMs(4, 14, 0)),
        starred: true,
        tags: const ['phone'],
      ),
    ),
    node(
      item(
        'Water the plants',
        id: 'plants',
        when: const WhenDto.allDay('2026-12-04'),
        repeat: daily,
      ),
    ),
    node(
      item(
        'Renew passport',
        id: 'passport',
        when: const WhenDto.allDay('2026-12-06'),
        deadline: '2026-12-14',
        priority: 'H',
        tags: const ['errand'],
      ),
    ),
    node(trip, [
      withParent(
        item(
          'Find a place to stay',
          id: 'stay',
          when: const WhenDto.allDay('2026-12-05'),
        ),
        'trip',
      ),
      withParent(
        item(
          'Book flights',
          id: 'flights',
          deadline: '2026-12-07',
          priority: 'M',
        ),
        'trip',
      ),
    ]),
    node(
      item(
        'Weekly review',
        id: 'review',
        when: WhenDto.at(utcMs(6, 17, 0)),
        repeat: weekly,
      ),
    ),
  ];
  final completed = [
    item(
      'Send the invoices',
      id: 'invoices',
      completed: true,
      completedAt: utcMs(4, 9, 0),
    ),
  ];
  ListKeyDto key(ListSummaryDto s) => s.key;
  final engine = FakeEngineApi()
    ..listsResult = [mine, work, groceries]
    ..views[mine.key] = view(mine, open: open, completed: completed)
    ..views[work.key] = view(
      work,
      open: [
        node(item('Prepare the quarterly report', list: key(work))),
        node(item('Review the design doc', list: key(work))),
        node(item('1:1 with Sam', list: key(work))),
      ],
    )
    ..views[groceries.key] = view(
      groceries,
      open: [
        for (final t in ['Oat milk', 'Coffee beans', 'Lemons', 'Bread'])
          node(item(t, list: key(groceries))),
      ],
    )
    ..starredResult = [open.first.task];
  for (final n in open) {
    engine.tasks[n.task.id] = n.task;
    for (final s in n.subtasks) {
      engine.tasks[s.id] = s;
    }
  }
  return engine;
}

void main() {
  setUpAll(loadGoldenFonts);

  goldenTest(
    '$_out/phone-home',
    marketingEngine,
    mode: DeviceMode.synced,
    account: const AccountRecord(
      email: 'me@example.com',
      clientId: 'fake-client',
      keyFormat: 2,
    ),
  );
}
