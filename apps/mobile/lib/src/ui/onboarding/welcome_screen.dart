import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../core/engine.dart';
import '../account/sign_in_flow.dart';
import '../error_text.dart';
import '../scope.dart';
import '../theme.dart';
import '../common/inline_error.dart';

/// The first screen: Create account, Sign in, Set up with a code, or stay on
/// this device. Create account is always offered: there is no server yet
/// (the form says when a server takes no new accounts).
class WelcomeScreen extends StatefulWidget {
  const WelcomeScreen({super.key});

  @override
  State<WelcomeScreen> createState() => _WelcomeScreenState();
}

class _WelcomeScreenState extends State<WelcomeScreen> {
  String? _error;

  Future<void> _localOnly() async {
    final scope = VelvetScope.of(context);
    setState(() => _error = null);
    try {
      await scope.accounts.chooseLocalOnly();
    } on Object catch (e) {
      if (!mounted) return;
      setState(
        () => _error = e is VelvetException
            ? errorSentence(e)
            : "Couldn't switch to this device only. Try again.",
      );
      return;
    }
    // Leaving Welcome (the mode changed) calls `hooks.onLeftWelcome`.
  }

  @override
  Widget build(BuildContext context) {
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
                    'Welcome to Velvet',
                    textAlign: TextAlign.center,
                    style: text.headlineMedium,
                  ),
                  const SizedBox(height: 16),
                  Text(
                    'Sign in to sync your tasks across devices, or use Velvet '
                    'on this device only.',
                    textAlign: TextAlign.center,
                    style: text.bodyLarge,
                  ),
                  const SizedBox(height: 32),
                  FilledButton(
                    onPressed: () => context.push('/signup'),
                    child: const Text('Create account'),
                  ),
                  const SizedBox(height: 12),
                  OutlinedButton(
                    onPressed: () => context.push('/signin'),
                    child: const Text('Sign in'),
                  ),
                  const SizedBox(height: 12),
                  OutlinedButton(
                    onPressed: () => context.push('/code'),
                    child: const Text('Set up with a code'),
                  ),
                  const SizedBox(height: 12),
                  TextButton(
                    onPressed: _localOnly,
                    child: const Text('Use on this device only'),
                  ),
                  if (_error case final e?) InlineError(e),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// [SignInFlow] opened from Welcome: the server field starts at the last used
/// server; done leaves Welcome for the board.
class WelcomeSignIn extends StatelessWidget {
  const WelcomeSignIn(this.start, {super.key});

  final SignInStart start;

  @override
  Widget build(BuildContext context) {
    return SignInFlow(
      start: start,
      server: VelvetScope.of(context).settings.serverUrl,
      onDone: (_) => context.go('/'),
    );
  }
}
