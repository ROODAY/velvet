import 'core/engine.dart';
import 'rust/api/types.dart';
import 'state/settings.dart';
import 'util/date_labels.dart';
import 'package:timezone/timezone.dart' as tz;

/// Only when built with `--dart-define=VELVET_SEED=true` (never set for releases, so the compiler drops it): skips the welcome page
/// and fills an empty store with sample tasks, so screens can be eyeballed.
Future<void> seedForDebug(EngineApi engine, AppSettings settings) async {
  if (settings.mode != DeviceMode.welcome) return;
  final now = DateTime.now();
  final today = todayYmd(now, tz.local);
  for (final l in engine.lists(today)) {
    final v = engine.listView(l.key, today);
    if (v.open.isNotEmpty || v.completed.isNotEmpty) return;
  }
  settings.mode = DeviceMode.local;

  Future<String> add(
    String title, {
    ListKeyDto list = const ListKeyDto.myTasks(),
    String? parent,
    WhenDto? when,
    String? deadline,
    bool starred = false,
    RepeatRuleDto? repeat,
  }) async {
    final out = await engine.exec(
      CommandDto.addTask(
        NewTaskDto(
          list: list,
          parent: parent,
          title: title,
          details: '',
          when: when,
          deadline: deadline,
          starred: starred,
          repeat: repeat,
          tags: const [],
        ),
      ),
    );
    return (out as CommandOutputDto_Task).field0;
  }

  // `--dart-define=VELVET_SEED_SOON=<seconds>` (tool/e2e.sh reminders): three
  // timed tasks that come due that many seconds after the start.
  const soon = int.fromEnvironment('VELVET_SEED_SOON');
  if (soon > 0) {
    final due = now.add(const Duration(seconds: soon)).millisecondsSinceEpoch;
    await add('Soon tap', when: WhenDto.at(due));
    await add('Soon act', when: WhenDto.at(due));
    await add('Soon done', when: WhenDto.at(due));
  }

  final errands =
      (await engine.exec(const CommandDto.createList(name: 'Errands')))
          as CommandOutputDto_List;
  await add('Post parcel', list: errands.field0);
  await add(
    'Notify me',
    when: WhenDto.at(now.add(const Duration(hours: 3)).millisecondsSinceEpoch),
    starred: true,
  );
  await add(
    'Repeat test',
    when: WhenDto.allDay(today),
    repeat: const RepeatRuleDto(
      freq: FreqDto.daily,
      interval: 1,
      weekdays: [],
      end: RepeatEndDto.never(),
    ),
  );
  final timed = await add(
    'Timed task',
    when: WhenDto.allDay(addDays(today, 19)),
  );
  await add(
    'Ref task one',
    parent: timed,
    when: WhenDto.allDay(addDays(today, 1)),
  );
  await add('Parent', deadline: today);
  final done = await add('Finished thing');
  await engine.exec(CommandDto.complete(id: done));
}
