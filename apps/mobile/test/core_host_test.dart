// Runs the real Rust core on the host. Build it first: `cargo build -p velvet-mobile`.
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/reminders/reminder_scheduler.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:velvet/src/rust/api/types.dart';

import 'support/fake_reminders.dart';
import 'support/fakes.dart';

String _libPath() {
  final name = Platform.isWindows
      ? 'velvet_mobile.dll'
      : Platform.isMacOS
      ? 'libvelvet_mobile.dylib'
      : 'libvelvet_mobile.so';
  return '${Directory.current.path}/../../target/debug/$name';
}

CommandDto _add(String title) => CommandDto.addTask(
  NewTaskDto(
    list: const ListKeyDto.myTasks(),
    title: title,
    details: '',
    starred: false,
    tags: const [],
  ),
);

void main() {
  final lib = File(_libPath());
  final skip = lib.existsSync()
      ? null
      : 'host library missing: run `cargo build -p velvet-mobile` (looked for ${lib.path})';

  late RustEngineApi api;

  setUpAll(() async {
    if (skip != null) return;
    await initRust(externalLibrary: ExternalLibrary.open(lib.path));
    api = RustEngineApi();
  });

  // Order matters: the engine is a process singleton, so this runs before open.
  test('not_open_is_storage_kind', skip: skip, () {
    expect(
      () => api.lists('2026-12-04'),
      throwsA(isA<VelvetException>().having((e) => e.kind, 'kind', 'storage')),
    );
  });

  test('real_core_add_and_view', skip: skip, () async {
    final dir = Directory.systemTemp.createTempSync('velvet_host_test');
    // The engine keeps the store open for the process; the OS temp cleans up.
    await api.open(dir.path, 'UTC');

    final out = await api.exec(_add('Buy milk'));
    expect(out, isA<CommandOutputDto_Task>());

    final view = api.listView(const ListKeyDto.myTasks(), '2026-12-04');
    expect(view.open.map((n) => n.task.title), contains('Buy milk'));
    final id = (out as CommandOutputDto_Task).field0;
    expect(api.task(id)?.title, 'Buy milk');

    await expectLater(
      api.exec(_add('')),
      throwsA(
        isA<VelvetException>().having((e) => e.kind, 'kind', 'invalid_input'),
      ),
    );
    expect(
      () => api.lists('not-a-date'),
      throwsA(
        isA<VelvetException>().having((e) => e.kind, 'kind', 'invalid_input'),
      ),
    );
  });

  test('tags_and_priority_through_the_real_core', skip: skip, () async {
    final out = await api.exec(
      const CommandDto.addTask(
        NewTaskDto(
          list: ListKeyDto.myTasks(),
          title: 'Tagged',
          details: '',
          starred: false,
          priority: 'H',
          tags: ['shop', 'errand'],
        ),
      ),
    );
    final id = (out as CommandOutputDto_Task).field0;
    expect(api.task(id)?.tags, ['errand', 'shop']);

    await api.exec(
      CommandDto.updateTask(
        id: id,
        patch: const TaskPatchDto(
          when: PatchWhen.keep(),
          deadline: PatchDate.keep(),
          repeat: PatchRepeat.keep(),
          nag: PatchNag.keep(),
          priority: PatchPriority.clear(),
          addTags: ['home'],
          removeTags: ['shop'],
        ),
      ),
    );
    expect(api.task(id)?.priority, isNull);
    expect(api.tags(), const [
      TagSummaryDto(name: 'errand', openCount: 1, totalCount: 1),
      TagSummaryDto(name: 'home', openCount: 1, totalCount: 1),
    ]);
    expect(api.checkTag('#work'), 'work');
    expect(api.ownPriorities(), isEmpty);
    expect(
      () => api.checkTag('two words'),
      throwsA(
        isA<VelvetException>().having((e) => e.kind, 'kind', 'invalid_input'),
      ),
    );
  });

  test('changes_is_one_broadcast_stream', skip: skip, () async {
    final a = api.changes();
    final b = api.changes();
    expect(a.isBroadcast, isTrue);
    final got = <int>[];
    final sub1 = a.listen(got.add);
    final got2 = <int>[];
    final sub2 = b.listen(got2.add);
    await api.exec(_add('watched'));
    await Future<void>.delayed(const Duration(milliseconds: 500));
    expect(got, isNotEmpty);
    expect(got2, got);
    await sub1.cancel();
    await sub2.cancel();
  });

  // The reminder rules run in the core: the scheduler only moves the data.
  test('reminders_through_the_real_core', skip: skip, () async {
    SharedPreferences.setMockInitialValues({});
    final settings = await AppSettings.load();
    // 2030-06-10 09:30 UTC; the engine's zone is UTC.
    final now = DateTime.utc(2030, 6, 10, 9, 30);
    String id(CommandOutputDto o) => (o as CommandOutputDto_Task).field0;

    Future<void> addWhen(String title, WhenDto when) async {
      final t = id(await api.exec(_add(title)));
      await api.exec(
        CommandDto.updateTask(
          id: t,
          patch: TaskPatchDto(
            when: PatchWhen.set_(when),
            deadline: const PatchDate.keep(),
            repeat: const PatchRepeat.keep(),
            nag: const PatchNag.keep(),
            priority: const PatchPriority.keep(),
            addTags: const [],
            removeTags: const [],
          ),
        ),
      );
    }

    await addWhen('R day', const WhenDto.allDay('2030-06-10'));
    await addWhen(
      'R later',
      WhenDto.at(DateTime.utc(2030, 6, 10, 10, 30).millisecondsSinceEpoch),
    );

    // Reminder time 09:00: the date-only reminder is half an hour late.
    final on = FakeNotifier();
    await ReminderScheduler(api, settings, on, FakeClock(now)).replan();
    expect(on.shown.map((n) => n.title), ['Late: R day']);
    expect(on.shown.single.allDay, isTrue);
    expect(on.pending.map((n) => n.title), ['R later']);
    expect(on.pending.single.at, DateTime.utc(2030, 6, 10, 10, 30));
    expect(settings.shownReminders, hasLength(1));

    // The same plan again shows nothing new: the core skips shown keys.
    await ReminderScheduler(api, settings, on, FakeClock(now)).replan();
    expect(on.shown, hasLength(1));
    expect(on.pending, hasLength(1));

    // Date-only reminders off: only the timed one is left.
    SharedPreferences.setMockInitialValues({});
    final off = await AppSettings.load();
    off.reminderMinutes = null;
    final offNotifier = FakeNotifier();
    await ReminderScheduler(api, off, offNotifier, FakeClock(now)).replan();
    expect(offNotifier.shown, isEmpty);
    expect(offNotifier.pending.map((n) => n.title), ['R later']);
  });
  test('account_helpers_cross_the_bridge', skip: skip, () async {
    final raw = api.newKey();
    expect(raw, hasLength(43));
    final words = api.keyWords(raw);
    expect(words.split(' '), hasLength(24));
    expect(api.parseKey(words.toUpperCase()).key, raw);

    final link = api.pairLink('https://tasks.example.test/', 'g-123', raw);
    final code = api.parsePairCode(link);
    expect(
      code,
      PairCodeDto.pair(
        server: 'https://tasks.example.test',
        grant: 'g-123',
        key: raw,
      ),
    );
    expect(code.toString(), isNot(contains(raw)));
    expect(code.toString(), isNot(contains('g-123')));
    expect(
      () => api.parseKey(link),
      throwsA(
        isA<VelvetException>().having((e) => e.kind, 'kind', 'invalid_input'),
      ),
    );

    expect(api.strength('password1', const []).score, lessThan(3));

    final bad = SessionConfigDto(
      server: 'https://tasks.example.test',
      token: 'not-a-token',
      clientId: 'not-a-uuid',
      key: raw,
      keyFormat: 2,
    );
    await expectLater(
      api.syncSession(bad),
      throwsA(
        isA<VelvetException>()
            .having((e) => e.kind, 'kind', 'invalid_input')
            .having(
              (e) => e.message,
              'message',
              isNot(contains('not-a-token')),
            ),
      ),
    );
  });
}
