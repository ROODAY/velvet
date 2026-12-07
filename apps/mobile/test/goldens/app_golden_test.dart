@Tags(['golden'])
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/state/settings.dart';

import 'golden_support.dart';

void main() {
  setUpAll(loadGoldenFonts);

  goldenTest('welcome', emptyEngine, mode: DeviceMode.welcome);

  goldenTest(
    'settings_local',
    emptyEngine,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.settings_outlined));
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'settings_synced',
    emptyEngine,
    mode: DeviceMode.synced,
    syncKey: 'prio1:secretsecretsecret',
    drive: (t) async {
      await t.tap(find.byIcon(Icons.settings_outlined));
      await t.pumpAndSettle();
    },
  );
}
