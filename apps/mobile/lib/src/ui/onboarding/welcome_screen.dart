import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../state/settings.dart';
import '../scope.dart';
import '../theme.dart';

/// The first screen: Create a key, Join with one, or stay on this device.
class WelcomeScreen extends StatelessWidget {
  const WelcomeScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    final text = Theme.of(context).textTheme;
    return Scaffold(
      backgroundColor: cardColor(Theme.of(context).colorScheme),
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.symmetric(horizontal: 32, vertical: 24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 420),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    'Welcome to Prio',
                    textAlign: TextAlign.center,
                    style: text.headlineMedium,
                  ),
                  const SizedBox(height: 16),
                  Text(
                    'Your tasks are encrypted with a sync key that only you '
                    'hold. Start a new one, join with a key from another '
                    'device, or use Prio on this device only.',
                    textAlign: TextAlign.center,
                    style: text.bodyLarge,
                  ),
                  const SizedBox(height: 32),
                  FilledButton(
                    onPressed: () => context.push('/pair/create'),
                    child: const Text('Create new key'),
                  ),
                  const SizedBox(height: 12),
                  OutlinedButton(
                    onPressed: () => context.push('/pair/join'),
                    child: const Text('Join with existing key'),
                  ),
                  const SizedBox(height: 12),
                  TextButton(
                    onPressed: () {
                      scope.settings.mode = DeviceMode.local;
                      scope.hooks.onLeftWelcome();
                    },
                    child: const Text('Use on this device only'),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
