import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/views.dart';
import '../../util/tags.dart';
import '../common/run_command.dart';
import '../common/undo_snackbar.dart';
import '../error_text.dart';
import '../scope.dart';
import '../theme.dart';

String _tasks(int n) => '$n ${n == 1 ? 'task' : 'tasks'}';

/// "Edit tags": every tag with its number of open tasks, to rename or delete
/// on all its tasks at once (after Google Keep's "Edit labels").
class EditTagsScreen extends StatelessWidget {
  const EditTagsScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final s = Theme.of(context).colorScheme;
    final surface = cardColor(s);
    return Scaffold(
      backgroundColor: surface,
      appBar: AppBar(backgroundColor: surface, title: const Text('Edit tags')),
      body: ListenableBuilder(
        listenable: scope.views,
        builder: (context, _) {
          final tags = scope.engine.tags();
          if (tags.isEmpty) {
            return Padding(
              padding: const EdgeInsets.all(16),
              child: Text(
                "No tags yet. Add them on a task's page.",
                style: TextStyle(fontSize: 16, color: s.onSurfaceVariant),
              ),
            );
          }
          return ListView(
            // Room for the Undo message under the last one.
            padding: const EdgeInsets.only(bottom: 80),
            children: [
              for (final t in tags)
                ListTile(
                  key: ValueKey(t.name),
                  contentPadding: const EdgeInsetsDirectional.only(
                    start: 16,
                    end: 4,
                  ),
                  title: Text('#${t.name}', semanticsLabel: 'Tag ${t.name}'),
                  trailing: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        '${t.openCount}',
                        semanticsLabel: '${t.openCount} open',
                        style: TextStyle(
                          fontSize: 14,
                          color: s.onSurfaceVariant,
                        ),
                      ),
                      const SizedBox(width: 8),
                      IconButton(
                        tooltip: 'Rename ${t.name}',
                        onPressed: () => _rename(context, t.name),
                        icon: const Icon(Icons.edit_outlined),
                      ),
                      IconButton(
                        tooltip: 'Delete ${t.name}',
                        onPressed: () => _delete(context, t),
                        icon: const Icon(Icons.delete_outline),
                      ),
                    ],
                  ),
                ),
            ],
          );
        },
      ),
    );
  }

  Future<void> _rename(BuildContext context, String tag) {
    final scope = VelvetScope.of(context);
    final messenger = ScaffoldMessenger.of(context);
    return showDialog<void>(
      context: context,
      builder: (_) => _RenameDialog(
        scope: scope,
        tag: tag,
        onRenamed: (change) => _changed(
          scope,
          messenger,
          change,
          '${change.merged ? 'Merged into' : 'Renamed to'} #${change.to}',
        ),
      ),
    );
  }

  Future<void> _delete(BuildContext context, TagSummaryDto t) async {
    final scope = VelvetScope.of(context);
    final messenger = ScaffoldMessenger.of(context);
    final ok = await _confirm(
      context,
      title: 'Remove #${t.name} from ${_tasks(t.totalCount)}?',
      action: 'Remove',
    );
    if (!ok) return;
    final out = await runCommand(
      scope,
      CommandDto.deleteTag(tag: t.name),
      failed: (_) => showNote(messenger, "Couldn't delete the tag"),
    );
    if (out == null) return;
    _changed(scope, messenger, TagChange(t.name, null), '#${t.name} removed');
  }

  /// Tells the open pages of [change], and offers its Undo.
  static void _changed(
    VelvetScope scope,
    ScaffoldMessengerState messenger,
    TagChange change,
    String message,
  ) {
    scope.views.tagChanged(change);
    showUndoSnackbar(messenger, message, () async {
      if (await undoLast(scope, messenger)) {
        scope.views.tagChanged(change.undo());
      }
    });
  }
}

Future<bool> _confirm(
  BuildContext context, {
  required String title,
  String? text,
  required String action,
}) async =>
    await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(title),
        content: text == null ? null : Text(text),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: Text(action),
          ),
        ],
      ),
    ) ??
    false;

/// Renames [tag] and closes. A name another tag has asks to merge the two.
class _RenameDialog extends StatefulWidget {
  const _RenameDialog({
    required this.scope,
    required this.tag,
    required this.onRenamed,
  });

  final VelvetScope scope;
  final String tag;

  /// Called once it is renamed: after the dialog was closed too, as the rename
  /// can wait behind a sync and still goes through.
  final ValueChanged<TagChange> onRenamed;

  @override
  State<_RenameDialog> createState() => _RenameDialogState();
}

class _RenameDialogState extends State<_RenameDialog> {
  late final _name = TextEditingController(text: widget.tag);
  String? _error;
  bool _busy = false;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  bool get _canSave => _name.text.trim().isNotEmpty && !_busy;

  /// Not closed, nor closing (it is still mounted then).
  bool get _open => mounted && (ModalRoute.of(context)?.isCurrent ?? false);

  Future<void> _save() async {
    if (!_canSave) return;
    final tag = widget.tag;
    final onRenamed = widget.onRenamed;
    final navigator = Navigator.of(context);
    if (_name.text.trimRight() == tag) return navigator.pop();
    final String name;
    try {
      name = widget.scope.engine.checkTag(_name.text);
    } on VelvetException catch (e) {
      setState(() => _error = errorSentence(e));
      return;
    }
    var out = await _send(name, merge: false);
    var merged = false;
    if (out == 'duplicate_tag_name' && mounted && _open) {
      merged = await _confirm(
        context,
        title: 'Merge into #$name?',
        text: 'Tasks with #$tag get #$name instead.',
        action: 'Merge',
      );
      if (!merged || !mounted) return;
      out = await _send(name, merge: true);
    }
    if (out != null) return;
    if (_open) navigator.pop();
    onRenamed(TagChange(tag, name, merged: merged));
  }

  /// The kind of the refusal, null when it is renamed. Any but a name that
  /// exists shows in the dialog.
  Future<String?> _send(String name, {required bool merge}) async {
    setState(() {
      _busy = true;
      _error = null;
    });
    CommandFailure? failure;
    await runCommand(
      widget.scope,
      CommandDto.renameTag(tag: widget.tag, name: name, merge: merge),
      failed: (f) => failure = f,
    );
    final f = failure;
    if (mounted) {
      setState(() {
        _busy = false;
        _error = f == null || f.kind == 'duplicate_tag_name'
            ? null
            : f.kind == 'invalid_input'
            ? failureSentence(f)
            : "Couldn't rename the tag";
      });
    }
    return f?.kind;
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      // In landscape the keyboard leaves little room.
      scrollable: true,
      title: const Text('Rename tag'),
      content: TextField(
        controller: _name,
        autofocus: true,
        autocorrect: false,
        enableSuggestions: false,
        inputFormatters: [tagFormatter],
        onChanged: (_) => setState(() => _error = null),
        onSubmitted: (_) => _save(),
        decoration: InputDecoration(
          prefixText: '#',
          hintText: 'Enter tag name',
          errorText: _error,
          errorMaxLines: 3,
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
