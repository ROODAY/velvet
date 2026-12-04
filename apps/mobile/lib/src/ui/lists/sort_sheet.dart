import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';

const _sortLabels = <(SortModeDto, String)>[
  (SortModeDto.myOrder, 'My order'),
  (SortModeDto.date, 'Date'),
  (SortModeDto.deadline, 'Deadline'),
  (SortModeDto.starredRecently, 'Starred recently'),
  (SortModeDto.title, 'Title'),
];

/// "Sort by" for a list. The engine keeps the choice (`SetListSort`).
Future<void> showSortSheet(BuildContext context, ListKeyDto list) async {
  final scope = PrioScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final current = scope.views.lists
      .where((l) => l.key == list)
      .map((l) => l.sort)
      .firstOrNull;
  final chosen = await showModalBottomSheet<SortModeDto>(
    context: context,
    builder: (context) => SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Padding(
            padding: EdgeInsets.fromLTRB(24, 16, 24, 8),
            child: Text(
              'Sort by',
              style: TextStyle(fontSize: 20, fontWeight: FontWeight.w500),
            ),
          ),
          RadioGroup<SortModeDto>(
            groupValue: current,
            onChanged: (m) => Navigator.of(context).pop(m),
            child: Column(
              children: [
                for (final (mode, label) in _sortLabels)
                  RadioListTile<SortModeDto>(value: mode, title: Text(label)),
              ],
            ),
          ),
        ],
      ),
    ),
  );
  if (chosen == null || chosen == current) return;
  await runCommand(
    scope,
    CommandDto.setListSort(list: list, sort: chosen),
    failed: (_) => showNote(messenger, 'Couldn\'t change the sort order'),
  );
}
