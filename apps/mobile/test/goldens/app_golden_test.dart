@Tags(['golden'])
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';

import '../support/fake_engine.dart';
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
    account: _account,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.settings_outlined));
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'settings_signed_out',
    emptyEngine,
    account: _account,
    signedIn: false,
    status: SyncStatus.signedOut,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.settings_outlined));
      await t.pumpAndSettle();
    },
  );

  FakeEngineApi accountEngine() => emptyEngine()
    ..meResult = const MeDto(
      email: 'me@example.com',
      emailVerified: true,
      clientId: 'fake-client',
      keyFormat: 2,
    )
    ..sessionsResult = [
      _session(1, 'Velvet on Pixel 8', current: true),
      _session(2, 'Velvet on samsung SM-S918B'),
      _session(3, 'laptop agent', kind: 'token', scopes: ['sync']),
    ];

  goldenTest(
    'account_screen',
    accountEngine,
    account: _account,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.settings_outlined));
      await t.pumpAndSettle();
      await tapText(t, 'Account and devices');
    },
  );

  goldenTest(
    'account_taskwarrior',
    accountEngine,
    account: _account,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.settings_outlined));
      await t.pumpAndSettle();
      await tapText(t, 'Account and devices');
      final list = find
          .ancestor(of: find.text('Devices'), matching: find.byType(Scrollable))
          .first;
      final setUp = find.text('Set up Taskwarrior');
      await t.scrollUntilVisible(setUp, 200, scrollable: list);
      await t.pumpAndSettle();
      await tapText(t, 'Set up Taskwarrior');
      await t.enterText(
        find.byKey(const ValueKey('password-field')),
        'correct horse battery',
      );
      await t.pumpAndSettle();
      await t.tap(find.widgetWithText(FilledButton, 'Set up'));
      await t.pumpAndSettle();
      await t.scrollUntilVisible(find.text('Hide'), 200, scrollable: list);
      await t.pumpAndSettle();
    },
  );
}

const _account = AccountRecord(
  email: 'me@example.com',
  clientId: 'fake-client',
  keyFormat: 2,
);

SessionInfoDto _session(
  int id,
  String name, {
  bool current = false,
  String kind = 'device',
  List<String> scopes = const ['sync'],
}) => SessionInfoDto(
  id: id,
  kind: kind,
  name: name,
  scopes: scopes,
  createdMs: DateTime.utc(2026, 11, 20).millisecondsSinceEpoch,
  lastUsedMs: DateTime.utc(2026, 12, 4, 9).millisecondsSinceEpoch,
  current: current,
);

/// 24 words, for the words step.
const _words =
    'abandon ability able about above absent absorb abstract absurd abuse '
    'access accident account accuse achieve acid acoustic acquire across act '
    'action actor actress actual';
