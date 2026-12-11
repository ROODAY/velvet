@Timeout(Duration(minutes: 5))
library;

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_timezone/flutter_timezone.dart';
import 'package:integration_test/integration_test.dart';
import 'package:path_provider/path_provider.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';

import 'support.dart';
import 'test_log.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  loggedTestWidgets('opens_adds_syncs', (tester) async {
    await initRust();
    final support = await getApplicationSupportDirectory();
    final dir = Directory('${support.path}/prio')..createSync(recursive: true);
    final tz = (await FlutterTimezone.getLocalTimezone()).identifier;
    final api = RustEngineApi();
    await api.open(dir.path, tz);

    await api.exec(
      const CommandDto.addTask(
        NewTaskDto(
          list: ListKeyDto.myTasks(),
          title: 'From phone',
          details: '',
          starred: false,
        ),
      ),
    );

    final key = e2eKey();
    if (key != null) {
      await api.sync(e2eServer()!, key);
    }

    final today = DateTime.now().toIso8601String().substring(0, 10);
    final titles = api
        .listView(const ListKeyDto.myTasks(), today)
        .open
        .map((n) => n.task.title)
        .toList();
    expect(titles, contains('From phone'));
    if (key != null) {
      expect(titles, contains('From CLI'));
    }
  });
}
