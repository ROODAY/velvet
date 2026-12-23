@Tags(['golden'])
library;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';

import '../support/pump_app.dart';
import 'golden_support.dart';

Future<void> _startDraft(WidgetTester t, String title) async {
  await tapTip(t, 'Create new task');
  await t.enterText(find.widgetWithText(TextField, 'New task'), title);
  await t.pump();
}

Future<void> _openDateDialog(WidgetTester t) async {
  await _startDraft(t, 'Call the bank');
  await tapTip(t, 'Set date/time');
}

Future<void> _openRepeats(WidgetTester t) async {
  await tapText(t, 'Book flights');
  await tapText(t, 'Add date/time');
  await tapText(t, 'Repeat');
}

void main() {
  setUpAll(loadGoldenFonts);

  goldenTest(
    'add_sheet',
    richEngine,
    drive: (t) => _startDraft(t, 'Pay the electricity bill'),
  );

  goldenTest(
    'add_sheet_from_starred_long_title',
    richEngine,
    drive: (t) async {
      await t.tap(find.byIcon(Icons.star).first);
      await t.pumpAndSettle();
      await _startDraft(
        t,
        'Ask the landlord about the heating, the window in the kitchen and '
        'the spare key',
      );
    },
  );

  goldenTest(
    'add_sheet_priority',
    richEngine,
    drive: (t) async {
      await _startDraft(t, 'Pay the electricity bill');
      await tapTip(t, 'Set priority');
      await tapText(t, 'High');
    },
  );

  goldenTest('detail_links', () {
    final engine = richEngine();
    engine.tasks['milk'] = item(
      'Buy milk from https://shop.example/milk?size=2 before noon',
      id: 'milk',
      details: 'Opening hours: https://shop.example/hours. Bring a bag.',
    );
    return engine;
  }, drive: (t) => tapText(t, 'Buy milk'));

  goldenTest(
    'add_sheet_details_and_date',
    richEngine,
    drive: (t) async {
      await _startDraft(t, 'Pay the electricity bill');
      await tapTip(t, 'Add details');
      await t.enterText(
        find.widgetWithText(TextField, 'Add details'),
        'Account 4471, due Friday',
      );
      await tapTip(t, 'Set date/time');
      await tapText(t, 'Done');
    },
  );

  goldenTest(
    'discard_draft_dialog',
    richEngine,
    drive: (t) async {
      await _startDraft(t, 'Half written');
      await t.tapAt(const Offset(200, 30));
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'detail_timed_deadline_subtask',
    detailEngine,
    drive: (t) => tapText(t, 'Plan trip'),
  );

  goldenTest(
    'detail_priority_and_tags',
    priorityEngine,
    drive: (t) => tapText(t, 'Renew passport'),
  );

  goldenTest(
    'detail_priority_and_tags_large_text',
    priorityEngine,
    textScale: 2,
    drive: (t) => tapText(t, 'Renew passport'),
  );

  goldenTest(
    'detail_own_priority_and_long_tag',
    priorityEngine,
    drive: (t) => tapText(t, 'Clean out the garage'),
  );

  goldenTest(
    'tag_picker',
    priorityEngine,
    drive: (t) async {
      await tapText(t, 'Renew passport');
      await tapText(t, 'Add tags');
    },
  );

  goldenTest(
    'tag_picker_create',
    priorityEngine,
    drive: (t) async {
      await tapText(t, 'Renew passport');
      await tapText(t, 'Add tags');
      await t.enterText(
        find.widgetWithText(TextField, 'Search or create tags'),
        'gard',
      );
      await t.pump();
    },
  );

  goldenTest(
    'edit_tags',
    priorityEngine,
    drive: (t) async {
      await tapTip(t, 'More options');
      await tapText(t, 'Edit tags');
    },
  );

  goldenTest(
    'edit_tags_delete_confirm',
    priorityEngine,
    drive: (t) async {
      await tapTip(t, 'More options');
      await tapText(t, 'Edit tags');
      await tapTip(t, 'Delete errand');
    },
  );

  goldenTest(
    'edit_tags_rename',
    priorityEngine,
    drive: (t) async {
      await tapTip(t, 'More options');
      await tapText(t, 'Edit tags');
      await tapTip(t, 'Rename errand');
    },
  );

  goldenTest(
    'edit_tags_rename_landscape',
    priorityEngine,
    drive: (t) async {
      await tapTip(t, 'More options');
      await tapText(t, 'Edit tags');
      await tapTip(t, 'Rename errand');
      // A phone on its side, the keyboard open.
      t.view.physicalSize = const Size(860, 400) * goldenDpr;
      t.view.viewInsets = const FakeViewPadding(bottom: 250 * goldenDpr);
    },
  );

  goldenTest(
    'detail_repeating',
    richEngine,
    drive: (t) => tapText(t, 'Water plants'),
  );

  goldenTest('date_dialog', richEngine, drive: _openDateDialog);

  goldenTest(
    'time_dialog',
    richEngine,
    drive: (t) async {
      await _openDateDialog(t);
      await tapText(t, 'Set time');
    },
  );

  goldenTest(
    'deadline_picker',
    richEngine,
    drive: (t) async {
      await tapText(t, 'Pay rent');
      await tapText(t, 'Add deadline');
    },
  );

  goldenTest('repeats_weekly', richEngine, drive: _openRepeats);

  goldenTest(
    'repeats_monthly',
    richEngine,
    drive: (t) async {
      await _openRepeats(t);
      await t.tap(find.byKey(const Key('repeat-freq')));
      await t.pumpAndSettle();
      await t.tap(find.text('month').last);
      await t.pumpAndSettle();
    },
  );

  goldenTest(
    'move_task_sheet',
    richEngine,
    drive: (t) async {
      await tapText(t, 'Book flights');
      await tapText(t, 'My Tasks');
    },
  );
}
