import 'package:flutter/material.dart';

/// A dialog that asks for a name: a title, [field], Cancel and [action]. In
/// landscape the keyboard leaves room for one line, so the buttons are then
/// beside the field, without the title.
class NameDialog extends StatefulWidget {
  const NameDialog({
    super.key,
    required this.title,
    required this.field,
    required this.action,
    required this.onAction,
  });

  final String title;
  final TextField field;
  final String action;

  /// Null while there is nothing to save.
  final VoidCallback? onAction;

  @override
  State<NameDialog> createState() => _NameDialogState();
}

class _NameDialogState extends State<NameDialog> {
  /// Keeps the field's focus, and so the keyboard, when the layout changes.
  final _field = GlobalKey();

  @override
  Widget build(BuildContext context) {
    final buttons = [
      TextButton(
        onPressed: () => Navigator.of(context).pop(),
        child: const Text('Cancel'),
      ),
      TextButton(onPressed: widget.onAction, child: Text(widget.action)),
    ];
    final field = KeyedSubtree(key: _field, child: widget.field);
    return LayoutBuilder(
      builder: (context, box) {
        final room = box.maxHeight - MediaQuery.viewInsetsOf(context).bottom;
        if (room >= MediaQuery.textScalerOf(context).scale(240)) {
          return AlertDialog(
            scrollable: true,
            title: Text(widget.title),
            content: field,
            actions: buttons,
          );
        }
        return AlertDialog(
          scrollable: true,
          semanticLabel: widget.title,
          insetPadding: const EdgeInsets.symmetric(horizontal: 40, vertical: 4),
          contentPadding: const EdgeInsets.fromLTRB(24, 8, 12, 12),
          content: SizedBox(
            width: 560,
            child: Row(
              children: [
                Expanded(child: field),
                const SizedBox(width: 8),
                ...buttons,
              ],
            ),
          ),
        );
      },
    );
  }
}
