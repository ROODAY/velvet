import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../state/settings.dart';
import '../../state/sync_controller.dart';
import '../../util/date_labels.dart';
import '../scope.dart';

/// The one-line description of [status] (the web's `syncText`, without the
/// last-synced time). [pendingUpload]: the server of an unfinished upload.
String syncText(SyncStatus status, {String? pendingUpload}) => switch (status) {
  SyncStatus.local => 'Sync is off on this device',
  SyncStatus.idle => 'Up to date',
  SyncStatus.syncing => 'Syncing…',
  SyncStatus.offline => 'Offline',
  SyncStatus.rejected => "The server refused this device's sync.",
  SyncStatus.unknownAccount => 'This server has no tasks for your account.',
  SyncStatus.historyMismatch => historyMismatchText,
  SyncStatus.uploadPending => uploadPendingText(pendingUpload),
  SyncStatus.error => "Couldn't sync",
  SyncStatus.signedOut => 'Signed out. Sign in again to keep syncing.',
  SyncStatus.emailUnconfirmed =>
    'Confirm your email to start syncing. Your tasks are safe on this device.',
  SyncStatus.rotationInProgress =>
    'Sync paused: your encryption key is being replaced.',
  SyncStatus.rotationUnfinished =>
    "Your last key replacement didn't finish. Cancel it to keep syncing.",
  SyncStatus.disabled => "This account is disabled. Ask the server's operator.",
  SyncStatus.updateRequired => 'Update Velvet to keep syncing',
};

/// A status that needs the person to act, shown as an error that links to
/// Settings.
bool needsAction(SyncStatus status) => switch (status) {
  SyncStatus.rejected ||
  SyncStatus.unknownAccount ||
  SyncStatus.historyMismatch ||
  SyncStatus.uploadPending ||
  SyncStatus.error ||
  SyncStatus.signedOut ||
  SyncStatus.emailUnconfirmed ||
  SyncStatus.rotationUnfinished ||
  SyncStatus.disabled ||
  SyncStatus.updateRequired => true,
  SyncStatus.local ||
  SyncStatus.idle ||
  SyncStatus.syncing ||
  SyncStatus.offline ||
  SyncStatus.rotationInProgress => false,
};

/// A quiet one-line sync status under the title. Nothing in local mode or when
/// all is well; being offline is a muted note, never an error. A status that
/// [needsAction] shows an error, and it links to Settings.
class SyncIndicator extends StatelessWidget {
  const SyncIndicator({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    return ListenableBuilder(
      listenable: Listenable.merge([scope.sync, scope.settings]),
      builder: (context, _) {
        if (scope.settings.mode != DeviceMode.synced) {
          return const SizedBox.shrink();
        }
        final sync = scope.sync;
        final s = Theme.of(context).colorScheme;
        final last = sync.lastSynced;
        final since = last == null
            ? null
            : relativeTime(
                last.millisecondsSinceEpoch,
                scope.clock.now().millisecondsSinceEpoch,
                tz.local,
              );
        final status = sync.status;
        final isError = needsAction(status);
        final text = switch (status) {
          SyncStatus.local || SyncStatus.idle => '',
          SyncStatus.offline =>
            since == null ? 'Offline' : 'Offline · last synced $since',
          SyncStatus.syncing ||
          SyncStatus.rotationInProgress => syncText(status),
          SyncStatus.error => "Couldn't sync. Check Settings.",
          // The account statuses: the web's words, verbatim.
          SyncStatus.signedOut ||
          SyncStatus.emailUnconfirmed ||
          SyncStatus.rotationUnfinished ||
          SyncStatus.disabled ||
          SyncStatus.updateRequired => syncText(status),
          SyncStatus.rejected ||
          SyncStatus.unknownAccount ||
          SyncStatus.historyMismatch ||
          SyncStatus.uploadPending =>
            '${syncText(status, pendingUpload: sync.unfinishedUploadTo)} '
                'Check Settings.',
        };
        if (text.isEmpty) return const SizedBox.shrink();
        final color = isError ? s.error : s.onSurfaceVariant;
        return Semantics(
          liveRegion: true,
          child: InkWell(
            onTap: isError ? () => context.push('/settings') : null,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 4),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  if (isError) ...[
                    Icon(Icons.error_outline, size: 16, color: color),
                    const SizedBox(width: 6),
                  ],
                  Flexible(
                    child: Text(
                      text,
                      textAlign: TextAlign.center,
                      style: TextStyle(fontSize: 12, color: color),
                    ),
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}
