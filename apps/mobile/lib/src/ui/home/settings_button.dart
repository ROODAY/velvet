import 'dart:async';

import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../state/settings.dart';
import '../../util/versions.dart';
import '../scope.dart';

/// Opens Settings. A dot on it says that the app and its server are on
/// different versions; Settings says more. Checked when the app opens, when it
/// comes back to the front, and after Settings (a sign-in there, say).
class SettingsButton extends StatefulWidget {
  const SettingsButton({super.key});

  @override
  State<SettingsButton> createState() => _SettingsButtonState();
}

class _SettingsButtonState extends State<SettingsButton>
    with WidgetsBindingObserver {
  bool _differ = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    unawaited(_check());
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) unawaited(_check());
  }

  Future<void> _check() async {
    // Dependencies aren't readable in initState; the scope is stable.
    await Future<void>.value();
    if (!mounted) return;
    final scope = VelvetScope.of(context);
    var differ = false;
    if (scope.settings.mode == DeviceMode.synced) {
      try {
        final a = await scope.accounts.account();
        if (a != null && a.signedIn) {
          final info = await scope.accounts.serverInfo(a.server);
          final app = await scope.platform.version();
          differ = olderSide(app.name, info.version) != null;
        }
      } on Object {
        return; // Offline: what was known stays.
      }
    }
    if (mounted && differ != _differ) setState(() => _differ = differ);
  }

  @override
  Widget build(BuildContext context) => IconButton.filledTonal(
    tooltip: _differ ? 'Settings (app and server versions differ)' : 'Settings',
    onPressed: () async {
      await context.push('/settings');
      await _check();
    },
    icon: Badge(
      isLabelVisible: _differ,
      child: const Icon(Icons.settings_outlined),
    ),
  );
}
