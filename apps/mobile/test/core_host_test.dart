// Runs the real Rust core on the host. Build it first: `cargo build -p prio-mobile`.
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';

String _libPath() {
  final name = Platform.isWindows
      ? 'prio_mobile.dll'
      : Platform.isMacOS
      ? 'libprio_mobile.dylib'
      : 'libprio_mobile.so';
  return '${Directory.current.path}/../../target/debug/$name';
}

CommandDto _add(String title) => CommandDto.addTask(
  NewTaskDto(
    list: const ListKeyDto.myTasks(),
    title: title,
    details: '',
    starred: false,
  ),
);

void main() {
  final lib = File(_libPath());
  final skip = lib.existsSync()
      ? null
      : 'host library missing: run `cargo build -p prio-mobile` (looked for ${lib.path})';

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
      throwsA(isA<PrioException>().having((e) => e.kind, 'kind', 'storage')),
    );
  });

  test('real_core_add_and_view', skip: skip, () async {
    final dir = Directory.systemTemp.createTempSync('prio_host_test');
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
        isA<PrioException>().having((e) => e.kind, 'kind', 'invalid_input'),
      ),
    );
    expect(
      () => api.lists('not-a-date'),
      throwsA(
        isA<PrioException>().having((e) => e.kind, 'kind', 'invalid_input'),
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
}
