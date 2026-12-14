import 'dart:async';

import 'package:flutter/material.dart';

import '../../push/push_service.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';
import 'settings_screen.dart' show SettingsTile;

/// Where a person learns to install a push app.
final pushAppUrl = Uri.parse('https://docs.ntfy.sh/subscribe/phone/');

/// The row's second line for [state] ([label]: the push app's name).
String? instantSyncSubtitle(InstantSyncState state, String? label) =>
    switch (state) {
      InstantSyncState.on => 'On, through ${label ?? 'your push app'}',
      InstantSyncState.off => 'Off',
      InstantSyncState.noDistributor =>
        'Install a push app such as ntfy for instant sync',
      InstantSyncState.choose => 'Choose a push app',
      InstantSyncState.unavailable =>
        "Instant sync isn't available right now. Velvet still syncs about "
            'every 15 minutes.',
      InstantSyncState.hidden => null,
    };

/// Settings → Sync: Instant sync, a switch with what it is doing. Tapping the
/// row opens the install page or the picker when that is the next step.
class InstantSyncRow extends StatelessWidget {
  const InstantSyncRow(this.service, {super.key});

  final PushService service;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: service,
      builder: (context, _) {
        final state = service.state;
        if (state == InstantSyncState.hidden) return const SizedBox.shrink();
        return SettingsTile(
          icon: Icons.bolt_outlined,
          title: 'Instant sync',
          subtitle: instantSyncSubtitle(state, service.distributorLabel),
          trailing: Switch(
            value: service.enabled,
            onChanged: (on) => unawaited(service.setEnabled(on)),
          ),
          onTap: switch (state) {
            InstantSyncState.noDistributor => () => _install(context),
            InstantSyncState.choose => () => _pick(context),
            _ => null,
          },
        );
      },
    );
  }

  Future<void> _install(BuildContext context) async {
    final io = VelvetScope.of(context).io;
    final messenger = ScaffoldMessenger.of(context);
    try {
      await io.openUrl(pushAppUrl);
    } on Object {
      showNote(messenger, "Couldn't open the page.");
    }
  }

  Future<void> _pick(BuildContext context) async {
    final apps = await service.distributors();
    if (!context.mounted) return;
    final chosen = await showDialog<String>(
      context: context,
      builder: (context) => SimpleDialog(
        title: const Text('Choose a push app'),
        children: [
          for (final a in apps)
            SimpleDialogOption(
              onPressed: () => Navigator.pop(context, a.package),
              child: Text(a.label),
            ),
        ],
      ),
    );
    if (chosen != null) await service.choose(chosen);
  }
}
