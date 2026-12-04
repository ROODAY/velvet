import 'package:flutter/material.dart';

import '../state/settings.dart';
import 'scope.dart';

// Stand-ins until Task 7 (settings, welcome).

class SettingsPlaceholder extends StatelessWidget {
  const SettingsPlaceholder({super.key});

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: const Text('Settings')),
    body: const SizedBox.shrink(),
  );
}

class WelcomePlaceholder extends StatelessWidget {
  const WelcomePlaceholder({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    return Scaffold(
      body: Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Text('Welcome to Prio', style: TextStyle(fontSize: 24)),
            const SizedBox(height: 16),
            FilledButton(
              onPressed: () => scope.settings.mode = DeviceMode.local,
              child: const Text('Use on this device'),
            ),
          ],
        ),
      ),
    );
  }
}
