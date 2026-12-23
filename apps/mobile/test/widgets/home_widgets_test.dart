import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:timezone/data/latest.dart' as tzdata;
import 'package:timezone/timezone.dart' as tz;
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/widgets/home_widgets.dart';
import 'package:velvet/src/widgets/widget_open.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';
import '../support/pump_app.dart';

void main() {
  late FakeEngineApi engine;
  late AppSettings settings;
  late Directory dir;
  late HomeWidgets widgets;
  var refreshes = 0;
  final list = summary('Errands', open: 2);

  setUp(() async {
    tzdata.initializeTimeZones();
    tz.setLocalLocation(tz.getLocation('America/New_York'));
    SharedPreferences.setMockInitialValues({});
    settings = await AppSettings.load()
      ..mode = DeviceMode.local;
    dir = await Directory.systemTemp.createTemp('velvet_widgets');
    refreshes = 0;
    engine = FakeEngineApi()..listsResult = [list];
    engine.views[list.key] = view(list, open: [node(item('Milk', id: 'm'))]);
    widgets = HomeWidgets(
      engine,
      settings,
      FakeClock(testNow),
      dir,
      refresh: () async => refreshes++,
    );
  });
  tearDown(() => dir.delete(recursive: true));

  File file() => File('${dir.path}/widgets.json');
  Map<String, Object?> firstRow() {
    final lists = widgets.content()['lists']! as List;
    return ((lists.last as Map)['rows'] as List).first as Map<String, Object?>;
  }

  test('a row has its dates as they are, and its occurrence', () {
    // 9:30 PM in New York on the 4th: already the 5th in UTC.
    final at = DateTime.utc(2026, 12, 5, 2, 30).millisecondsSinceEpoch;
    engine.views[list.key] = view(
      list,
      open: [
        node(
          item(
            'Pills',
            id: 'p',
            when: WhenDto.at(at),
            starred: true,
            nag: 15,
            repeatText: 'every monday',
          ),
        ),
      ],
    );
    expect(firstRow(), {
      'id': 'p',
      'key': 'p|$at',
      'title': 'Pills',
      'day': '2026-12-04',
      'at': at,
      'star': true,
      'repeat': true,
      'nag': true,
    });

    engine.views[list.key] = view(
      list,
      open: [
        node(item('Rent', id: 'r', when: const WhenDto.allDay('2026-12-04'))),
      ],
    );
    final noon = DateTime.utc(2026, 12, 4, 17).millisecondsSinceEpoch;
    expect(firstRow()['key'], 'r|$noon');
    expect(firstRow().containsKey('at'), isFalse);

    // Only a deadline: its day is the occurrence.
    engine.views[list.key] = view(
      list,
      open: [node(item('Tax', id: 'x', deadline: '2026-12-04'))],
    );
    expect(firstRow()['key'], 'x|$noon');
  });

  test('subtasks follow their parent, completed ones left out', () {
    engine.views[list.key] = view(
      list,
      open: [
        node(item('Trip', id: 't'), [
          item('Hotel', id: 'h'),
          item('Train', id: 'n', completed: true),
        ]),
      ],
    );
    final l = (widgets.content()['lists']! as List).last as Map;
    expect((l['id'], l['name']), ('n:Errands', 'Errands'));
    final rows = (l['rows'] as List).cast<Map<String, Object?>>();
    expect(rows.map((r) => (r['title'], r['sub'])), [
      ('Trip', null),
      ('Hotel', true),
    ]);
  });

  test('a row has its priority and all its tags', () {
    List<Map<String, Object?>> rows() =>
        (((widgets.content()['lists']! as List).last as Map)['rows'] as List)
            .cast();
    engine.views[list.key] = view(
      list,
      open: [
        node(item('Pay', id: 'p', priority: 'H', tags: ['bank', 'home']), [
          item('Call', id: 'c', priority: 'later', tags: ['phone']),
        ]),
        node(item('Milk', id: 'm')),
      ],
    );
    expect(rows().map((r) => [r['priority'], r['tags']]), [
      [
        'H',
        ['bank', 'home'],
      ],
      [
        'later',
        ['phone'],
      ],
      [null, null],
    ]);
    expect(rows().last.keys, ['id', 'key', 'title']);
  });

  test('in a list sorted by priority, the first of each has a heading', () {
    engine.views[list.key] = view(
      list,
      open: [
        node(item('Pay', priority: 'H'), [
          item('Call', priority: 'L'),
        ], const HeadingDto.priority('H')),
        node(item('Rent', priority: 'H')),
        // The user's own, spelled as another heading.
        node(
          item('Walk', priority: 'null'),
          const [],
          const HeadingDto.priority('null'),
        ),
        node(item('Milk'), const [], const HeadingDto.priority()),
      ],
    );
    final l = (widgets.content()['lists']! as List).last as Map;
    final rows = (l['rows'] as List).cast<Map<String, Object?>>();
    expect(rows.map((r) => (r['title'], r['priority'], r['head'])), [
      ('Pay', 'H', true),
      ('Call', 'L', null),
      ('Rent', 'H', null),
      ('Walk', 'null', true),
      ('Milk', null, true),
    ]);

    // By date the widget has no headings.
    engine.views[list.key] = view(
      list,
      open: [node(item('Milk'), const [], const HeadingDto.today())],
    );
    expect(firstRow().containsKey('head'), isFalse);
  });

  test('a long list is cut', () {
    engine.views[list.key] = view(
      list,
      open: [for (var i = 0; i < 201; i++) node(item('t$i'))],
    );
    final l = (widgets.content()['lists']! as List).last as Map;
    expect((l['rows'] as List).length, maxWidgetRows);
    expect(l['more'], isTrue);
  });

  test('written when it changed, gone with the data', () async {
    await widgets.update();
    expect(jsonDecode(await file().readAsString()), widgets.content());
    expect(refreshes, 1);
    await widgets.update();
    expect(refreshes, 1);
    expect(dir.listSync(), hasLength(1));

    settings.mode = DeviceMode.welcome;
    await widgets.update();
    expect(await file().exists(), isFalse);
    expect(refreshes, 2);
    await widgets.update();
    expect(refreshes, 2);
  });

  test('drawn again when a priority or a tag changed', () async {
    Future<void> change(TaskItemDto t) {
      engine.views[list.key] = view(list, open: [node(t)]);
      return widgets.update();
    }

    await change(item('Milk'));
    await change(item('Milk', priority: 'H'));
    expect(refreshes, 2);
    await change(item('Milk', priority: 'H', tags: ['shop']));
    expect(refreshes, 3);
    await change(item('Milk', priority: 'H', tags: ['shop']));
    expect(refreshes, 3);
  });

  test('drawn again in another zone', () async {
    await widgets.update();
    tz.setLocalLocation(tz.getLocation('Europe/London'));
    await widgets.update();
    expect(refreshes, 2);
  });

  test('nothing is left behind or written back after the data went', () async {
    await File('${file().path}.1.part').writeAsString('Milk');
    settings.mode = DeviceMode.welcome;
    await widgets.update();
    expect(dir.listSync(), isEmpty);

    // A background run whose settings are from before that.
    settings.mode = DeviceMode.local;
    SharedPreferences.setMockInitialValues({});
    await widgets.update();
    expect(dir.listSync(), isEmpty);
  });

  test('what a tap opens', () {
    OpenAdd add(String link) => WidgetOpen.parse(link)! as OpenAdd;
    expect((WidgetOpen.parse('velvet://task?id=a-b')! as OpenTask).id, 'a-b');
    final named = add('velvet://add?list=n%3AA%20%26%20B');
    expect(named.list, const ListKeyDto.named('A & B'));
    expect(named.pickList, isFalse);
    expect(add('velvet://add?list=my').list, const ListKeyDto.myTasks());
    expect(add('velvet://add?list=starred').list, isNull);
    final agenda = add('velvet://add?day=2026-12-04');
    expect((agenda.day, agenda.pickList), ('2026-12-04', true));
    expect(WidgetOpen.parse(null), isNull);
    expect(WidgetOpen.parse('https://example.com/task?id=1'), isNull);
  });
}
