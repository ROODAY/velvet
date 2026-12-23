import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../common/menu_sheet.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';

const _sortLabels = <(SortModeDto, String)>[
  (SortModeDto.myOrder, 'My order'),
  (SortModeDto.date, 'Date'),
  (SortModeDto.deadline, 'Deadline'),
  (SortModeDto.priority, 'Priority'),
  (SortModeDto.starredRecently, 'Starred recently'),
  (SortModeDto.title, 'Title'),
];

/// "Sort by" for a list. The engine keeps the choice (`SetListSort`).
Future<void> showSortSheet(BuildContext context, ListKeyDto list) async {
  final scope = VelvetScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final current = scope.views.lists
      .where((l) => l.key == list)
      .map((l) => l.sort)
      .firstOrNull;
  final chosen = await showMenuSheet<SortModeDto>(
    context,
    header: 'Sort by',
    options: [for (final (mode, label) in _sortLabels) (mode, label)],
    selected: current,
  );
  if (chosen == null || chosen == current) return;
  await runCommand(
    scope,
    CommandDto.setListSort(list: list, sort: chosen),
    failed: (_) => showNote(messenger, 'Couldn\'t change the sort order'),
  );
}

/// "Sort by" for Starred: as a list's, without My order (there is no order
/// across lists). The engine keeps the choice (`SetStarredSort`), synced.
Future<void> showStarredSortSheet(BuildContext context) async {
  final scope = VelvetScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final current = scope.views.starred.sort;
  final chosen = await showMenuSheet<SortModeDto>(
    context,
    header: 'Sort by',
    // Its default first, then a list's order.
    options: [
      for (final (mode, label) in _sortLabels)
        if (mode == SortModeDto.starredRecently) (mode, label),
      for (final (mode, label) in _sortLabels)
        if (mode != SortModeDto.myOrder && mode != SortModeDto.starredRecently)
          (mode, label),
    ],
    selected: current,
  );
  if (chosen == null || chosen == current) return;
  await runCommand(
    scope,
    CommandDto.setStarredSort(sort: chosen),
    failed: (_) => showNote(messenger, 'Couldn\'t change the sort order'),
  );
}
