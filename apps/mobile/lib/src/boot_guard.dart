import 'dart:async';

import 'package:flutter/material.dart';

/// Shown when the bootstrap before the first frame fails or times out, so the
/// app never stays blank. "Try again" runs the bootstrap again in-process.
class BootErrorApp extends StatelessWidget {
  const BootErrorApp({super.key, required this.onRetry});

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Velvet',
      home: Scaffold(
        body: Center(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Text(
                "Velvet couldn't start",
                style: TextStyle(fontSize: 20, fontWeight: FontWeight.w500),
              ),
              const SizedBox(height: 16),
              FilledButton(onPressed: onRetry, child: const Text('Try again')),
            ],
          ),
        ),
      ),
    );
  }
}

/// Runs [boot]. On any failure or timeout the failing step is logged by name
/// only (never the error text) and [show] gets a [BootErrorApp] whose button
/// runs the whole guarded boot again.
Future<void> guardedBoot(
  Future<void> Function() boot, {
  required void Function(Widget app) show,
  void Function(String line) log = _print,
}) async {
  try {
    await boot();
  } on Object catch (e) {
    final step = e is TimeoutException && e.message != null
        ? e.message!
        : e.runtimeType.toString();
    log('boot failed: $step');
    show(
      BootErrorApp(
        onRetry: () => unawaited(guardedBoot(boot, show: show, log: log)),
      ),
    );
  }
}

void _print(String line) => debugPrint(line);
