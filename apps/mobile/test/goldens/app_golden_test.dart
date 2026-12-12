@Tags(['golden'])
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/settings.dart';

import 'golden_support.dart';

void main() {
  setUpAll(loadGoldenFonts);

  goldenTest('welcome', emptyEngine, mode: DeviceMode.welcome);

  Future<void> fill(WidgetTester t, String password) async {
    await t.enterText(
      find.byKey(const ValueKey('signin-server')),
      'https://tasks.example.com/sync',
    );
    await t.enterText(
      find.byKey(const ValueKey('signin-email')),
      'me@example.com',
    );
    await t.enterText(find.byKey(const ValueKey('signin-password')), password);
    FocusManager.instance.primaryFocus?.unfocus();
    await t.pumpAndSettle();
  }

  goldenTest(
    'sign_in_form',
    emptyEngine,
    mode: DeviceMode.welcome,
    drive: (t) async {
      await tapText(t, 'Sign in');
      await fill(t, 'correct horse battery');
    },
  );

  goldenTest(
    'words_step',
    () => emptyEngine()
      ..answer('keyWords', _words)
      ..answer('checkSessionKey', KeyFoundDto.noData),
    mode: DeviceMode.welcome,
    drive: (t) async {
      await tapText(t, 'Create account');
      await fill(t, 'correct horse battery');
      await t.tap(find.byKey(const ValueKey('signin-submit')));
      await t.pumpAndSettle();
    },
  );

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

/// 24 words, for the words step.
const _words =
    'abandon ability able about above absent absorb abstract absurd abuse '
    'access accident account accuse achieve acid acoustic acquire across act '
    'action actor actress actual';
