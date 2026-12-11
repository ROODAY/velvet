import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../state/settings.dart';
import '../../state/sync_controller.dart';
import '../../util/date_labels.dart';
import '../scope.dart';

/// A quiet one-line sync status under the title. Nothing in local mode or when
/// all is well; being offline is a muted note, never an error. Only a rejected
/// key or a failed sync shows an error, and it links to Settings.
class SyncIndicator extends StatelessWidget {
  const SyncIndicator({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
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
        final (String text, bool isError) = switch (sync.status) {
          SyncStatus.local || SyncStatus.idle => ('', false),
          SyncStatus.syncing => ('Syncing…', false),
          SyncStatus.offline => (
            since == null ? 'Offline' : 'Offline · last synced $since',
            false,
          ),
          SyncStatus.rejected => (
            'The sync server rejected this device\'s key. Check Settings.',
            true,
          ),
          SyncStatus.unknownAccount => (
            '$unknownAccountText. Check Settings.',
            true,
          ),
          SyncStatus.historyMismatch => (
            '$historyMismatchText Check Settings.',
            true,
          ),
          SyncStatus.uploadPending => (
            '${uploadPendingText(sync.unfinishedUploadTo)} Check Settings.',
            true,
          ),
          SyncStatus.error => ('Couldn\'t sync. Check Settings.', true),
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
