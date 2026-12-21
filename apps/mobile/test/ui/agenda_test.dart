import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/ui/home/agenda_page.dart';

import '../support/fake_engine.dart';
import '../support/pump_app.dart';

// testNow is Fri 2026-12-04 10:00 UTC; the test zone is UTC.
const _errands = ListKeyDto.named('Errands');

AgendaRowDto _row(
  TaskItemDto t, {
  AgendaKindDto kind = AgendaKindDto.date,
  required String day,
  String listName = 'My Tasks',
  String? parentTitle,
  int openSubtasks = 0,
}) => AgendaRowDto(
  kind: kind,
  day: day,
  task: t,
  list: t.list,
  listName: listName,
  parentTitle: parentTitle,
  hasSubtasks: openSubtasks > 0,
  openSubtasks: openSubtasks,
);

final _trip = item(
  'Trip',
  id: 'trip',
  list: _errands,
  when: const WhenDto.allDay('2026-12-05'),
  deadline: '2026-12-08',
);

final _mum = item(
  'Call mum',
  id: 'mum',
  when: WhenDto.at(DateTime.utc(2026, 12, 4, 14, 18).millisecondsSinceEpoch),
);

AgendaViewDto _agenda() => AgendaViewDto(
  days: [
    AgendaDayDto(
      heading: const HeadingDto.past(),
      rows: [
        _row(
          item(
            'File taxes',
            id: 'taxes',
            when: const WhenDto.allDay('2026-12-01'),
            overdue: true,
          ),
          day: '2026-12-01',
        ),
        _row(
          item('Old deadline', id: 'old', deadline: '2026-12-02'),
          kind: AgendaKindDto.deadline,
          day: '2026-12-02',
        ),
      ],
    ),
    AgendaDayDto(
      heading: const HeadingDto.today(),
      rows: [
        _row(
          item('Submit report', id: 'report', deadline: '2026-12-04'),
          kind: AgendaKindDto.deadline,
          day: '2026-12-04',
        ),
        _row(_mum, day: '2026-12-04'),
      ],
    ),
    AgendaDayDto(
      heading: const HeadingDto.tomorrow(),
      rows: [
        _row(
          _trip,
          day: '2026-12-05',
          listName: 'Errands',
          parentTitle: 'Holiday',
        ),
      ],
    ),
    AgendaDayDto(
      heading: const HeadingDto.on_('2026-12-08'),
      rows: [
        _row(
          _trip,
          kind: AgendaKindDto.deadline,
          day: '2026-12-08',
          listName: 'Errands',
          parentTitle: 'Holiday',
        ),
      ],
    ),
  ],
);

FakeEngineApi _engine({AgendaViewDto? agenda}) {
  final mine = summary('My Tasks', open: 1);
  final errands = summary('Errands');
  return FakeEngineApi()
    ..listsResult = [mine, errands]
    ..views[mine.key] = view(mine, open: [node(item('Buy milk', id: 'a'))])
    ..views[errands.key] = view(errands)
    ..agendaResult = agenda ?? _agenda();
}

/// A phone's screen, so the whole agenda is built.
void _phone(WidgetTester tester) {
  tester.view.physicalSize = const Size(412, 915) * 3;
  tester.view.devicePixelRatio = 3;
  addTearDown(tester.view.reset);
}

Future<TestApp> _openAgenda(WidgetTester tester, FakeEngineApi engine) async {
  _phone(tester);
  final app = await pumpVelvet(tester, engine);
  await tester.tap(find.byIcon(Icons.event));
  await tester.pumpAndSettle();
  return app;
}

/// The title line of the [at]th row titled [title] (a deadline row's starts
/// with "Deadline").
Text _titleOf(WidgetTester tester, String title, {int at = 0}) => tester
    .widgetList<Text>(find.textContaining(title))
    .where((t) => t.textSpan != null)
    .elementAt(at);

/// The colour of the "Deadline" before a deadline row's title.
Color? _prefixColor(WidgetTester tester, String title, {int at = 0}) {
  final span = _titleOf(tester, title, at: at).textSpan! as TextSpan;
  return (span.children!.first as TextSpan).style!.color;
}

void main() {
  testWidgets('the Agenda tab comes before Starred', (tester) async {
    await pumpVelvet(tester, _engine());
    final agenda = tester.getTopLeft(find.byIcon(Icons.event)).dx;
    final starred = tester.getTopLeft(find.byIcon(Icons.star).first).dx;
    final mine = tester.getTopLeft(find.text('My Tasks').first).dx;
    expect(agenda, lessThan(starred));
    expect(starred, lessThan(mine));
    // It still opens on the first list.
    expect(find.text('Buy milk'), findsOneWidget);
  });

  testWidgets('days, rows and their chips', (tester) async {
    final engine = _engine();
    await _openAgenda(tester, engine);
    expect(engine.calls, contains('agenda:2026-12-04'));
    const headings = ['Past', 'Today', 'Tomorrow', 'Tue, Dec 8'];
    for (final h in headings) {
      expect(find.text(h), findsOneWidget, reason: h);
    }
    final ys = [for (final h in headings) tester.getTopLeft(find.text(h)).dy];
    expect(ys, orderedEquals([...ys]..sort()));
    expect(find.text('Nothing today'), findsNothing);

    // Under Past a row shows its date.
    expect(find.text('Tue, Dec 1'), findsOneWidget);
    expect(find.text('Due Wed, Dec 2'), findsOneWidget);
    // A timed row shows its time only; its day is the heading.
    expect(find.text('2:18 PM'), findsOneWidget);
    expect(find.text('Today, 2:18 PM'), findsNothing);
    // A deadline row says "Deadline" before the title.
    expect(
      _titleOf(tester, 'Submit report').textSpan!.toPlainText(),
      startsWith('Deadline'),
    );
    // Every row names its list; a subtask shows its parent.
    expect(find.text('Errands'), findsWidgets);
    expect(find.text('Holiday'), findsNWidgets(2));
    // No adding on the agenda.
    expect(find.byTooltip('Create new task'), findsNothing);
  });

  testWidgets('a task with a date and a deadline on other days shows twice', (
    tester,
  ) async {
    await _openAgenda(tester, _engine());
    expect(_titleOf(tester, 'Trip').textSpan!.toPlainText(), 'Trip');
    expect(
      _titleOf(tester, 'Trip', at: 1).textSpan!.toPlainText(),
      startsWith('Deadline'),
    );
    // The date row carries the deadline as a chip.
    expect(find.text('Due Tuesday'), findsOneWidget);
    expect(
      tester.getTopLeft(find.text('Due Tuesday')).dy,
      lessThan(tester.getTopLeft(find.text('Tue, Dec 8')).dy),
    );
  });

  testWidgets('a repeating row shows the repeat icon, all-day too', (
    tester,
  ) async {
    const daily = RepeatRuleDto(
      freq: FreqDto.daily,
      interval: 1,
      weekdays: [],
      end: RepeatEndDto.never(),
    );
    final today = item(
      'Water plants',
      id: 'water',
      when: const WhenDto.allDay('2026-12-04'),
      repeat: daily,
    );
    final later = item(
      'Bins out',
      id: 'bins',
      when: const WhenDto.allDay('2026-12-08'),
      deadline: '2026-12-09',
      repeat: daily,
    );
    final timed = item(
      'Stretch',
      id: 'stretch',
      when: WhenDto.at(DateTime.utc(2026, 12, 5, 9).millisecondsSinceEpoch),
      repeat: daily,
    );
    await _openAgenda(
      tester,
      _engine(
        agenda: AgendaViewDto(
          days: [
            AgendaDayDto(
              heading: const HeadingDto.today(),
              rows: [_row(today, day: '2026-12-04')],
            ),
            AgendaDayDto(
              heading: const HeadingDto.tomorrow(),
              rows: [_row(timed, day: '2026-12-05')],
            ),
            AgendaDayDto(
              heading: const HeadingDto.on_('2026-12-08'),
              rows: [_row(later, day: '2026-12-08')],
            ),
            AgendaDayDto(
              heading: const HeadingDto.on_('2026-12-09'),
              rows: [
                _row(later, kind: AgendaKindDto.deadline, day: '2026-12-09'),
              ],
            ),
          ],
        ),
      ),
    );
    Finder repeatIn(String title) => find.descendant(
      of: find.ancestor(
        of: find.textContaining(title),
        matching: find.byType(AgendaRow),
      ),
      matching: find.byIcon(Icons.repeat),
    );
    expect(repeatIn('Water plants'), findsOneWidget);
    expect(repeatIn('Stretch'), findsOneWidget);
    // The date row repeats; the deadline row is the deadline, not the repeat.
    expect(repeatIn('Bins out'), findsOneWidget);
  });

  testWidgets('a passed deadline is red, a coming one is not', (tester) async {
    await _openAgenda(tester, _engine());
    final s = Theme.of(tester.element(find.text('Past'))).colorScheme;
    expect(_prefixColor(tester, 'Old deadline'), s.error);
    expect(_prefixColor(tester, 'Submit report'), isNot(s.error));
    expect(_prefixColor(tester, 'Trip', at: 1), isNot(s.error));
    // A passed date is red too (the core's overdue).
    expect(tester.widget<Text>(find.text('Tue, Dec 1')).style!.color, s.error);
  });

  testWidgets('Today with nothing says so', (tester) async {
    await _openAgenda(
      tester,
      _engine(
        agenda: AgendaViewDto(
          days: [
            const AgendaDayDto(heading: HeadingDto.today(), rows: []),
            AgendaDayDto(
              heading: const HeadingDto.on_('2026-12-08'),
              rows: [_row(_trip, day: '2026-12-08', listName: 'Errands')],
            ),
          ],
        ),
      ),
    );
    expect(find.text('Today'), findsOneWidget);
    expect(find.text('Nothing today'), findsOneWidget);
    expect(find.text('Past'), findsNothing);
  });

  testWidgets('rows complete and open the editor', (tester) async {
    final engine = _engine()..tasks['mum'] = _mum;
    await _openAgenda(tester, engine);
    await tester.tap(find.byIcon(Icons.radio_button_unchecked).first);
    await tester.pumpAndSettle();
    expect(engine.commands, contains(const CommandDto.complete(id: 'taxes')));
    await tester.tap(find.textContaining('Call mum'));
    await tester.pumpAndSettle();
    expect(engine.calls, contains('task:mum'));
  });

  group('a parent on the agenda', () {
    final parent = item(
      'Move house',
      id: 'move',
      when: const WhenDto.allDay('2026-12-04'),
    );

    FakeEngineApi engine() {
      final mine = summary('My Tasks', open: 1);
      return _engine(
          agenda: AgendaViewDto(
            days: [
              AgendaDayDto(
                heading: const HeadingDto.today(),
                rows: [_row(parent, day: '2026-12-04', openSubtasks: 2)],
              ),
            ],
          ),
        )
        ..views[mine.key] = view(
          mine,
          open: [
            node(parent, [
              item('Pack', id: 'pack'),
              item('Clean', id: 'clean'),
            ]),
          ],
        )
        ..tasks['move'] = parent;
    }

    testWidgets('its editor does not offer Repeat', (tester) async {
      await _openAgenda(tester, engine());
      await tester.tap(find.textContaining('Move house'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Today'));
      await tester.pumpAndSettle();
      final tile = find.widgetWithText(ListTile, 'Repeat');
      expect(tester.widget<ListTile>(tile).enabled, isFalse);
      expect(find.text('Tasks with subtasks can\'t repeat.'), findsOneWidget);
    });

    testWidgets('completing it counts its open subtasks', (tester) async {
      await _openAgenda(tester, engine());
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
    final engine =
        _engine(
            agenda: AgendaViewDto(
              days: [
                AgendaDayDto(
                  heading: const HeadingDto.today(),
                  rows: [_row(water, day: '2026-12-04')],
                ),
              ],
            ),
          )
          ..execResult = const CommandOutputDto.successor('water2')
          ..tasks['water2'] = item(
            'Water plants',
            id: 'water2',
            when: const WhenDto.allDay('2026-12-05'),
          );
    await _openAgenda(tester, engine);
    await tester.tap(find.byIcon(Icons.radio_button_unchecked));
    await tester.pumpAndSettle();
    expect(find.text('Task completed. Next: Tomorrow'), findsOneWidget);
  });

  testWidgets('a completed task stays a moment, both its rows, then goes', (
    tester,
  ) async {
    final engine = _engine();
    await _openAgenda(tester, engine);
    // Completed, the core leaves Trip out (both its rows).
    final days = _agenda().days;
    engine.agendaResult = AgendaViewDto(days: [days[0], days[1]]);
    Finder trip = find.descendant(
      of: find.byType(AgendaRow),
      matching: find.textContaining('Trip'),
    );
    expect(trip, findsNWidgets(2));
    final circle = find.descendant(
      of: find.ancestor(of: trip.first, matching: find.byType(AgendaRow)),
      matching: find.byIcon(Icons.radio_button_unchecked),
    );
    await tester.tap(circle);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(trip, findsNWidgets(2));
    expect(find.text('Tomorrow'), findsOneWidget);
    expect(find.text('Task completed'), findsOneWidget);
    await tester.pump(const Duration(milliseconds: 200));
    await tester.pumpAndSettle();
    expect(trip, findsNothing);
    expect(find.text('Tomorrow'), findsNothing);
    expect(find.textContaining('Call mum'), findsOneWidget);
  });

  testWidgets('a completed repeat stays a moment before its next one shows', (
    tester,
  ) async {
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
    final next = item(
      'Water plants',
      id: 'water2',
      when: const WhenDto.allDay('2026-12-05'),
    );
    final engine =
        _engine(
            agenda: AgendaViewDto(
              days: [
                AgendaDayDto(
                  heading: const HeadingDto.today(),
                  rows: [_row(water, day: '2026-12-04')],
                ),
              ],
            ),
          )
          ..execResult = const CommandOutputDto.successor('water2')
          ..tasks['water2'] = next;
    await _openAgenda(tester, engine);
    engine.agendaResult = AgendaViewDto(
      days: [
        const AgendaDayDto(heading: HeadingDto.today(), rows: []),
        AgendaDayDto(
          heading: const HeadingDto.tomorrow(),
          rows: [_row(next, day: '2026-12-05')],
        ),
      ],
    );
    await tester.tap(find.byIcon(Icons.radio_button_unchecked));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.textContaining('Water plants'), findsOneWidget);
    expect(find.text('Tomorrow'), findsNothing);
    expect(find.text('Nothing today'), findsNothing);
    await tester.pump(const Duration(milliseconds: 200));
    await tester.pumpAndSettle();
    expect(find.textContaining('Water plants'), findsOneWidget);
    expect(find.text('Tomorrow'), findsOneWidget);
    expect(find.text('Nothing today'), findsOneWidget);
  });

  testWidgets('redraws on refresh (midnight, an engine change)', (
    tester,
  ) async {
    final engine = _engine();
    final app = await _openAgenda(tester, engine);
    expect(find.textContaining('Call mum'), findsOneWidget);
    engine.agendaResult = const AgendaViewDto(
      days: [AgendaDayDto(heading: HeadingDto.today(), rows: [])],
    );
    app.views.refresh();
    await tester.pumpAndSettle();
    expect(find.textContaining('Call mum'), findsNothing);
    expect(find.text('Nothing today'), findsOneWidget);
  });

  testWidgets('the add button comes back off the agenda', (tester) async {
    await _openAgenda(tester, _engine());
    expect(find.byTooltip('Create new task'), findsNothing);
    await tester.tap(find.byIcon(Icons.star).first);
    await tester.pumpAndSettle();
    expect(find.byTooltip('Create new task'), findsOneWidget);
  });

  group('the tab it opens on', () {
    Future<AppSettings> stored() async {
      await Future<void>.delayed(Duration.zero);
      return AppSettings.load();
    }

    testWidgets('the Agenda is remembered as agenda', (tester) async {
      await pumpVelvet(tester, _engine());
      await tester.tap(find.byIcon(Icons.event));
      await tester.pumpAndSettle();
      expect((await tester.runAsync(stored))!.lastList, 'agenda');
      await tester.tap(find.byIcon(Icons.star).first);
      await tester.pumpAndSettle();
      expect((await tester.runAsync(stored))!.lastList, 'starred');
      await tester.tap(find.text('Errands').first);
      await tester.pumpAndSettle();
      expect((await tester.runAsync(stored))!.lastList, 'list:Errands');
    });

    // Values saved before the Agenda existed keep their meaning: they are
    // ids, not tab positions.
    for (final (name, prefs, shows) in [
      ('the Agenda, the last one', {'lastList': 'agenda'}, 'Past'),
      (
        'the Agenda when chosen',
        {'lastList': 'starred', 'startList': 'agenda'},
        'Past',
      ),
      ('Starred, saved before', {'lastList': 'starred'}, 'No starred tasks'),
      ('My Tasks, saved before', {'lastList': 'my'}, 'Buy milk'),
      ('the first list when nothing is saved', <String, String>{}, 'Buy milk'),
    ]) {
      testWidgets('opens on $name', (tester) async {
        await pumpVelvet(tester, _engine(), prefs: prefs);
        expect(find.text(shows), findsOneWidget);
        expect(
          find.byTooltip('Create new task'),
          shows == 'Past' ? findsNothing : findsOneWidget,
        );
      });
    }
  });
}
