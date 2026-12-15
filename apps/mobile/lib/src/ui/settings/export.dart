import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';

/// Export: every task as a .json file, through the share sheet: the Velvet
/// backup, or with [taskwarrior] a Taskwarrior JSON export. A failure is a
/// snackbar on [messenger].
Future<void> exportTasks(
  VelvetScope scope,
  ScaffoldMessengerState messenger, {
  bool taskwarrior = false,
}) async {
  try {
    final out = await scope.engine.exec(
      taskwarrior
          ? const CommandDto.exportTaskwarrior()
          : const CommandDto.exportJson(),
    );
    if (out is! CommandOutputDto_Export) {
      showNote(messenger, "Couldn't export");
      return;
    }
    final d = scope.clock.now();
    String two(int n) => n.toString().padLeft(2, '0');
    final stem = taskwarrior ? 'velvet-taskwarrior' : 'velvet-export';
    final name = '$stem-${d.year}-${two(d.month)}-${two(d.day)}.json';
    await scope.io.shareFile(name, out.field0);
  } on Object {
    showNote(messenger, "Couldn't export");
  }
}

/// "Export" in a confirmation, for the tasks before they go (the same export
/// as Settings → Export).
class ExportButton extends StatefulWidget {
  const ExportButton({super.key});

  @override
  State<ExportButton> createState() => _ExportButtonState();
}

class _ExportButtonState extends State<ExportButton> {
  bool _busy = false;

  Future<void> _export() async {
    final scope = VelvetScope.of(context);
    final messenger = ScaffoldMessenger.of(context);
    setState(() => _busy = true);
    try {
      await exportTasks(scope, messenger);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) => OutlinedButton.icon(
    onPressed: _busy ? null : _export,
    icon: const Icon(Icons.file_download_outlined),
    label: const Text('Export'),
  );
}
