import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../common/menu_sheet.dart';
import '../scope.dart';

/// "Move task to": the lists in the engine's order, the task's own ticked.
/// Returns the chosen list (null if dismissed or unchanged).
Future<ListKeyDto?> showMoveToListSheet(
  BuildContext context,
  ListKeyDto current,
) {
  final lists = VelvetScope.of(context).views.lists;
  return showMenuSheet<ListKeyDto>(
    context,
    header: 'Move task to',
    options: [for (final l in lists) (l.key, l.name)],
    selected: current,
  ).then((k) => k == current ? null : k);
}
