import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../scope.dart';

/// "Move task to": the lists in the engine's order, the task's own ticked.
/// Returns the chosen list (null if dismissed or unchanged).
Future<ListKeyDto?> showMoveToListSheet(
  BuildContext context,
  ListKeyDto current,
) {
  return showModalBottomSheet<ListKeyDto>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (context) {
      final lists = PrioScope.of(context).views.lists;
      return SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Padding(
              padding: EdgeInsets.fromLTRB(24, 16, 24, 8),
              child: Text(
                'Move task to',
                style: TextStyle(fontSize: 20, fontWeight: FontWeight.w500),
              ),
            ),
            Flexible(
              child: ListView(
                shrinkWrap: true,
                children: [
                  for (final l in lists)
                    ListTile(
                      title: Text(l.name),
                      trailing: l.key == current
                          ? const Icon(Icons.check)
                          : null,
                      onTap: () => Navigator.of(
                        context,
                      ).pop(l.key == current ? null : l.key),
                    ),
                ],
              ),
            ),
          ],
        ),
      );
    },
  );
}
