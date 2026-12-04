import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';

enum _Choice { rename, delete, clearCompleted }

/// The list's ⋮ menu: Rename list, Delete list, Delete all completed tasks.
/// Returns the list's key afterwards (it changes on rename) or null if the
/// list is gone or nothing changed.
Future<ListKeyDto?> showListMenu(BuildContext context, ListKeyDto list) async {
  final scope = PrioScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  // The default list is the one that cannot be deleted.
  final isDefault = list == const ListKeyDto.myTasks();
  final choice = await showModalBottomSheet<_Choice>(
    context: context,
    builder: (context) => SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          ListTile(
            leading: const Icon(Icons.edit_outlined),
            title: const Text('Rename list'),
            onTap: () => Navigator.of(context).pop(_Choice.rename),
          ),
          ListTile(
            enabled: !isDefault,
            leading: const Icon(Icons.delete_outline),
            title: const Text('Delete list'),
            subtitle: isDefault
                ? const Text('Default list can\'t be deleted')
                : null,
            onTap: isDefault
                ? null
                : () => Navigator.of(context).pop(_Choice.delete),
          ),
          ListTile(
            leading: const Icon(Icons.done_all),
            title: const Text('Delete all completed tasks'),
            onTap: () => Navigator.of(context).pop(_Choice.clearCompleted),
          ),
        ],
      ),
    ),
  );
  if (choice == null || !context.mounted) return null;
  switch (choice) {
    case _Choice.rename:
      final current = scope.views.lists
          .where((l) => l.key == list)
          .map((l) => l.name)
          .firstOrNull;
      return _rename(context, scope, messenger, list, current ?? '');
    case _Choice.delete:
      final ok = await showDialog<bool>(
        context: context,
        builder: (context) => AlertDialog(
          title: const Text('Delete this list?'),
          content: const Text(
            'All tasks in this list will be permanently deleted',
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(context).pop(false),
              child: const Text('Cancel'),
            ),
            TextButton(
              onPressed: () => Navigator.of(context).pop(true),
              child: const Text('Delete'),
            ),
          ],
        ),
      );
      if (ok != true) return null;
      await runCommand(
        scope,
        CommandDto.deleteList(list: list),
        failed: (_) => showNote(messenger, 'Couldn\'t delete the list'),
      );
      return null;
    case _Choice.clearCompleted:
      final out = await runCommand(
        scope,
        CommandDto.deleteCompleted(list: list),
        failed: (_) => showNote(messenger, 'Couldn\'t delete completed tasks'),
      );
      if (out != null) {
        showUndoSnackbar(messenger, 'Completed tasks deleted', () async {
          await runCommand(
            scope,
            const CommandDto.undo(),
            failed: (_) => showNote(messenger, 'Couldn\'t undo'),
          );
        });
      }
      return null;
  }
}

Future<ListKeyDto?> _rename(
  BuildContext context,
  PrioScope scope,
  ScaffoldMessengerState messenger,
  ListKeyDto list,
  String current,
) {
  return showDialog<ListKeyDto>(
    context: context,
    builder: (_) => _RenameDialog(scope: scope, list: list, current: current),
  );
}

class _RenameDialog extends StatefulWidget {
  const _RenameDialog({
    required this.scope,
    required this.list,
    required this.current,
  });

  final PrioScope scope;
  final ListKeyDto list;
  final String current;

  @override
  State<_RenameDialog> createState() => _RenameDialogState();
}

class _RenameDialogState extends State<_RenameDialog> {
  late final _name = TextEditingController(text: widget.current);
  String? _error;
  bool _busy = false;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  bool get _canSave => _name.text.trim().isNotEmpty && !_busy;

  Future<void> _save() async {
    if (!_canSave) return;
    final name = _name.text.trim();
    final navigator = Navigator.of(context);
    if (name == widget.current) {
      navigator.pop();
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    final out = await runCommand(
      widget.scope,
      CommandDto.renameList(list: widget.list, name: name),
      failed: (f) {
        if (!mounted) return;
        setState(() {
          _busy = false;
          _error = f.kind == 'duplicate_list_name'
              ? 'A list with this name already exists'
              : 'Couldn\'t rename the list';
        });
      },
    );
    if (out != null && mounted) {
      navigator.pop(
        out is CommandOutputDto_List ? out.field0 : ListKeyDto.named(name),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text('Rename list'),
      content: TextField(
        controller: _name,
        autofocus: true,
        textCapitalization: TextCapitalization.sentences,
        onChanged: (_) => setState(() => _error = null),
        onSubmitted: (_) => _save(),
        decoration: InputDecoration(
          hintText: 'Enter list title',
          errorText: _error,
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(
          onPressed: _canSave ? _save : null,
          child: const Text('Rename'),
        ),
      ],
    );
  }
}
