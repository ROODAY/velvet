@Tags(['golden'])
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:velvet/src/state/sync_controller.dart';

import '../support/pump_app.dart';
import 'golden_support.dart';

void main() {
  setUpAll(loadGoldenFonts);

  goldenTest('home_all_chips', richEngine);

  goldenTest('home_priorities_and_tags', priorityEngine);

  goldenTest(
    'home_priorities_and_tags_large_text',
    priorityEngine,
    textScale: 2,
  );

  goldenTest(
    'home_completed_expanded',
    richEngine,
    drive: (t) => tapText(t, 'Completed (2)'),
  );

  goldenTest(
    'home_descriptions_and_sync_error',
    () {
      final engine = richEngine();
      final mine = engine.listsResult.first;
      const long =
          'Passport, tickets and the printed booking. Check the train times '
          'the evening before, they change at weekends and on holidays.';
      engine.views[mine.key] = view(
        mine,
        open: [
          node(item('Pack for the trip', id: 'pack', details: long), [
            withParent(
              item('Chargers', id: 'c', details: 'Phone, laptop'),
              'pack',
            ),
          ]),
          node(
            item(
              'Pay rent',
              id: 'rent',
              details: 'From the joint account',
              when: const WhenDto.allDay('2026-12-04'),
            ),
          ),
        ],
      );
      return engine;
    },
    account: const AccountRecord(
      email: 'a@example.test',
      clientId: '11111111-1111-4111-8111-111111111111',
      keyFormat: 2,
    ),
    status: SyncStatus.signedOut,
  );

  goldenTest('empty_list', emptyEngine);

  goldenTest(
    'empty_starred',
    emptyEngine,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.star).first);
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'starred_sort_sheet',
    richEngine,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.star).first);
      await t.pumpAndSettle();
      await tapTip(t, 'Change sort order');
    },
  );

  goldenTest(
    'agenda',
    richEngine,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.event));
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'search_results',
    richEngine,
    drive: (t) async {
      await tapTip(t, 'Search');
      await t.enterText(find.byType(TextField), 'milk');
      await t.pump(const Duration(milliseconds: 150));
    },
  );

  Future<void> tick(WidgetTester t, String option) async {
    await t.tap(find.widgetWithText(CheckboxListTile, option));
    await t.pumpAndSettle();
  }

  Future<void> filter(WidgetTester t) async {
    await tapTip(t, 'Search');
    await tapTip(t, 'Tags');
    await tick(t, '#errand');
  }

  goldenTest(
    'search_tag_sheet',
    priorityEngine,
    drive: (t) async {
      await filter(t);
      await tick(t, '#town');
    },
  );

  goldenTest(
    'search_filters',
    priorityEngine,
    drive: (t) async {
      await filter(t);
      await t.tapAt(const Offset(200, 30));
      await t.pumpAndSettle();
      await tapTip(t, 'Priority');
      await tick(t, 'High');
      await tick(t, 'No priority');
      await t.tapAt(const Offset(200, 30));
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'search_priority_sheet',
    priorityEngine,
    drive: (t) async {
      await tapTip(t, 'Search');
      await tapTip(t, 'Priority');
      await tick(t, 'High');
    },
  );

  goldenTest(
    'sort_sheet',
    richEngine,
    drive: (t) => tapTip(t, 'Change sort order'),
  );

  goldenTest(
    'list_menu_sheet',
    richEngine,
    drive: (t) => tapTip(t, 'More options'),
  );

  goldenTest(
    'delete_list_confirm',
    richEngine,
    drive: (t) async {
      await tapText(t, 'Errands');
      await tapTip(t, 'More options');
      await tapText(t, 'Delete list');
    },
  );

  goldenTest(
    'reorder_lists_sheet',
    richEngine,
    drive: (t) async {
      await t.longPress(find.text('Errands').first);
      await t.pumpAndSettle();
    },
  );
}
