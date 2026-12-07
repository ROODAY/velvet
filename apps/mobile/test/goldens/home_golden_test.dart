@Tags(['golden'])
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import 'golden_support.dart';

void main() {
  setUpAll(loadGoldenFonts);

  goldenTest('home_all_chips', richEngine);

  goldenTest(
    'home_completed_expanded',
    richEngine,
    drive: (t) => tapText(t, 'Completed (2)'),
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
