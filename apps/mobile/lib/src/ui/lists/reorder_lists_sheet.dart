import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';

/// "Reorder lists": every list with a drag handle at the left and an "Open
/// list" button at the right. Dragging sends `MoveList` (the tab order is the
/// engine's list order). Returns the list to open, if one was chosen.
Future<ListKeyDto?> showReorderListsSheet(BuildContext context) {
  final scope = VelvetScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  return showModalBottomSheet<ListKeyDto>(
    context: context,
    isScrollControlled: true,
    showDragHandle: true,
    builder: (context) => SafeArea(
      child: ConstrainedBox(
        constraints: BoxConstraints(
          maxHeight: MediaQuery.sizeOf(context).height * 0.7,
        ),
        child: ListenableBuilder(
          listenable: scope.views,
          builder: (context, _) {
            final lists = scope.views.lists;
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Padding(
                  padding: EdgeInsets.fromLTRB(24, 0, 24, 8),
                  child: Text(
                    'Reorder lists',
                    style: TextStyle(fontSize: 20, fontWeight: FontWeight.w500),
                  ),
                ),
                Flexible(
                  child: ReorderableListView.builder(
                    shrinkWrap: true,
                    buildDefaultDragHandles: false,
                    itemCount: lists.length,
                    onReorder: (from, newIndex) {
                      final to = newIndex > from ? newIndex - 1 : newIndex;
                      if (from == to) return;
                      runCommand(
                        scope,
                        CommandDto.moveList(list: lists[from].key, toIndex: to),
                        failed: (_) =>
                            showNote(messenger, 'Couldn\'t move the list'),
                      );
                    },
                    itemBuilder: (context, i) {
                      final l = lists[i];
                      return ListTile(
                        key: ValueKey(l.key),
                        leading: ReorderableDragStartListener(
                          index: i,
                          child: Semantics(
                            label: 'Drag to reorder ${l.name}',
                            child: const Icon(Icons.drag_indicator),
                          ),
                        ),
                        title: Text(
                          l.name,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                        ),
                        trailing: IconButton.filledTonal(
                          tooltip: 'Open list',
                          icon: const Icon(Icons.arrow_forward),
                          onPressed: () => Navigator.of(context).pop(l.key),
                        ),
                      );
                    },
                  ),
                ),
              ],
            );
          },
        ),
      ),
    ),
  );
}
