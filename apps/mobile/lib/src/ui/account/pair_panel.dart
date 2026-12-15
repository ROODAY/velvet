// Set up another device: "Show a setup code" makes a pairing code (10
// minutes, single use) and shows it as a QR and as text with Copy, the
// warning and a countdown. The port of the web's `PairPanel.tsx`, copy
// included. The code goes (from state too) on Hide, on expiry and when the
// screen is left (dispose). No FLAG_SECURE: the warning covers screenshots,
// as on the web.

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:qr_flutter/qr_flutter.dart';

import '../../account/account_service.dart' show PairCodeResult;
import '../common/copy_secret.dart';
import '../common/inline_error.dart';
import '../common/note_box.dart';
import '../scope.dart';
import 'password_prompt.dart' show passwordErrorText;

const pairWarningText =
    'Anyone with this code can sign in as you and read your tasks for the '
    "next 10 minutes. Don't share it or screenshot it.";

/// A setup code's lifetime, from when it arrived (the spec's 10 minutes).
const pairLifetime = Duration(minutes: 10);

/// How long a code that arrived at [received] has left at [now], from zero
/// to [pairLifetime].
Duration pairLeft(DateTime received, DateTime now) {
  final left = pairLifetime - now.difference(received);
  if (left.isNegative) return Duration.zero;
  return left > pairLifetime ? pairLifetime : left;
}

/// "Expires in N minutes" (rounded up), or null once it has expired.
String? expiresInText(Duration left) {
  if (left <= Duration.zero) return null;
  final n = (left.inMilliseconds + 59999) ~/ 60000;
  return n == 1 ? 'Expires in 1 minute' : 'Expires in $n minutes';
}

class PairPanel extends StatefulWidget {
  const PairPanel({super.key, required this.onHidden, this.disabled = false});

  /// A shown code went away (the device list may have a new device).
  final VoidCallback onHidden;

  /// No code can be made now (the email isn't confirmed).
  final bool disabled;

  @override
  State<PairPanel> createState() => _PairPanelState();
}

class _PairPanelState extends State<PairPanel> {
  PairCodeResult? _shown;
  bool _busy = false;
  bool _expired = false;
  String? _error;
  Timer? _tick;

  @override
  void dispose() {
    _tick?.cancel();
    _shown = null;
    super.dispose();
  }

  Future<void> _show() async {
    final accounts = VelvetScope.of(context).accounts;
    setState(() {
      _busy = true;
      _error = null;
      _expired = false;
    });
    try {
      final r = await accounts.pairCode();
      if (!mounted) return;
      setState(() => _shown = r);
      _tick?.cancel();
      _tick = Timer.periodic(const Duration(seconds: 1), (_) => _ticked());
    } on Object catch (e) {
      if (mounted) setState(() => _error = passwordErrorText(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  void _ticked() {
    final shown = _shown;
    if (shown == null || !mounted) return;
    final now = VelvetScope.of(context).clock.now();
    if (pairLeft(shown.receivedAt, now) == Duration.zero) {
      _hide(expired: true);
    } else {
      setState(() {});
    }
  }

  void _hide({bool expired = false}) {
    _tick?.cancel();
    _tick = null;
    setState(() {
      _shown = null;
      _expired = expired;
    });
    widget.onHidden();
  }

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final shown = _shown;
    final left = shown == null
        ? null
        : expiresInText(pairLeft(shown.receivedAt, scope.clock.now()));
    if (shown == null || left == null) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'A setup code signs another device in to this account with its '
            'key: no password or key to type. It works once.',
            style: Theme.of(context).textTheme.bodyMedium?.copyWith(
              color: Theme.of(context).colorScheme.onSurfaceVariant,
            ),
          ),
          if (_expired)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Semantics(
                liveRegion: true,
                child: const Text('This code has expired.'),
              ),
            ),
          const SizedBox(height: 8),
          OutlinedButton(
            onPressed: _busy || widget.disabled ? null : _show,
            child: const Text('Show a setup code'),
          ),
          if (_error case final e?) InlineError(e),
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const NoteBox(text: pairWarningText, warning: true),
        Center(
          child: Semantics(
            label: 'QR code of the setup code',
            image: true,
            child: QrImageView(
              data: shown.code,
              size: 220,
              errorCorrectionLevel: QrErrorCorrectLevel.M,
              // Dark on white in either theme, for any scanner.
              backgroundColor: Colors.white,
              padding: const EdgeInsets.all(12),
            ),
          ),
        ),
        const SizedBox(height: 8),
        SelectableText(shown.code, key: const ValueKey('setup-code')),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: CopyButton(
            key: const ValueKey('copy-setup-code'),
            text: shown.code,
            secret: true,
          ),
        ),
        Row(
          children: [
            Expanded(
              child: Text(
                left,
                style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
              ),
            ),
            TextButton(onPressed: _hide, child: const Text('Hide')),
          ],
        ),
      ],
    );
  }
}
