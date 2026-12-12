import 'package:flutter/material.dart';

import '../../rust/api/types.dart';

/// The help lines, also the join question's (and the web's).
const mergeHelp = 'Keep both. Lists with the same name are combined.';
const keepServerHelp =
    "Remove this device's tasks and use the ones from the server.";

/// The rejoin choice's words (the web's `REJOIN`).
const rejoinLabel = "Add this device's changes";
const rejoinHelp =
    "This device's changes since it last synced are added to the account's "
    "tasks. Use this when they're the same tasks under a new key.";

/// The choices after a `history_mismatch`, in Settings and in Join: "Use the
/// server's tasks" (asks first with [ReplaceDeviceDialog]: it drops this
/// device's unsynced changes) or "Merge" (at once). Never "keep this
/// device's", which would replace other devices' tasks on the server.
/// [onChoose] gets the confirmed mode. With [onRetryUpload] (an unfinished
/// upload, `upload_pending`) "Retry the upload" replaces "Merge", which would
/// sync the replica the upload rebuilt. [rejoin] (a device that synced with
/// the account before) adds "Add this device's changes" after "Merge".
class MismatchChoices extends StatelessWidget {
  const MismatchChoices({
    super.key,
    required this.busy,
    required this.onChoose,
    this.onRetryUpload,
    this.rejoin = false,
  });

  final bool busy;
  final void Function(JoinModeDto mode) onChoose;
  final VoidCallback? onRetryUpload;
  final bool rejoin;

  Future<void> _keepRemote(BuildContext context) async {
    final sure = await showDialog<bool>(
      context: context,
      builder: (_) => const ReplaceDeviceDialog(),
    );
    if (sure == true) onChoose(JoinModeDto.keepRemote);
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            FilledButton(
              onPressed: busy ? null : () => _keepRemote(context),
              child: const Text("Use the server's tasks"),
            ),
            if (onRetryUpload case final retry?)
              OutlinedButton(
                onPressed: busy ? null : retry,
                child: const Text('Retry the upload'),
              )
            else
              OutlinedButton(
                onPressed: busy ? null : () => onChoose(JoinModeDto.merge),
                child: const Text('Merge'),
              ),
            if (onRetryUpload == null && rejoin)
              OutlinedButton(
                onPressed: busy ? null : () => onChoose(JoinModeDto.rejoin),
                child: const Text(rejoinLabel),
              ),
          ],
        ),
        const SizedBox(height: 8),
        Text(
          onRetryUpload == null
              ? "Use the server's tasks: $keepServerHelp Merge: $mergeHelp"
                    "${rejoin ? ' $rejoinLabel: $rejoinHelp' : ''}"
              : "Use the server's tasks: $keepServerHelp",
          style: Theme.of(context).textTheme.bodySmall,
        ),
      ],
    );
  }
}

/// The confirmation before "Use the server's tasks" after a mismatch.
class ReplaceDeviceDialog extends StatelessWidget {
  const ReplaceDeviceDialog({super.key});

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return AlertDialog(
      title: const Text('Replace the tasks on this device?'),
      content: const Text(
        "This device's tasks will be removed and replaced with the server's. "
        'Changes made on this device that never synced will be lost.',
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: const Text('Cancel'),
        ),
        FilledButton(
          style: FilledButton.styleFrom(
            backgroundColor: scheme.error,
            foregroundColor: scheme.onError,
          ),
          onPressed: () => Navigator.pop(context, true),
          child: const Text("Replace this device's tasks"),
        ),
      ],
    );
  }
}
