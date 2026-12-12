// Asks for the account's password before an action that needs it (delete
// the account, show or replace the key, cancel a key replacement): the port
// of the web's `PasswordPrompt.tsx`, copy included.

import 'package:flutter/material.dart';

import '../../account/account_service.dart' show busyText;
import '../../core/engine.dart';
import '../common/inline_error.dart';

/// The server's `wrong_password`, in Prio's words.
const wrongPasswordText = "That password isn't right.";

/// A failed account request as a sentence (the web's `passwordErrorText`):
/// a wrong password in Prio's words, invalid input without its prefix,
/// anything else as its message. A non-Prio error gets a generic sentence:
/// its text could carry a secret.
String passwordErrorText(Object e) {
  if (e is! PrioException) return "Something went wrong. Try again.";
  if (e.code == 'wrong_password') return wrongPasswordText;
  if (e.code == 'busy') return busyText;
  final other = RegExp(
    r'^invalid input: (.*)$',
    dotAll: true,
  ).firstMatch(e.message)?.group(1);
  if (other == null) return e.message;
  if (other.isEmpty) return other;
  final t = other[0].toUpperCase() + other.substring(1);
  return RegExp(r'[.!?]$').hasMatch(t) ? t : '$t.';
}

/// A filled button in the error colours, for an action that can't be undone.
ButtonStyle destructiveStyle(ColorScheme scheme) => FilledButton.styleFrom(
  backgroundColor: scheme.error,
  foregroundColor: scheme.onError,
);

/// Shows the prompt: [title], [message] above the field, [extra] under it
/// (such as an Export button to use first), and [confirmLabel] ([destructive]:
/// in the error colours). [onSubmit] runs the action with the password; a
/// failure is shown in the prompt, which stays open. [busyText] is shown with
/// a spinner while it runs. Resolves to true once [onSubmit] succeeded,
/// false when cancelled. The prompt can't be closed while the action runs.
Future<bool> showPasswordPrompt(
  BuildContext context, {
  required String title,
  String? message,
  required String confirmLabel,
  bool destructive = false,
  Widget? extra,
  String? busyText,
  required Future<void> Function(String password) onSubmit,
}) async {
  final done = await showDialog<bool>(
    context: context,
    barrierDismissible: false,
    builder: (_) => PasswordPrompt(
      title: title,
      message: message,
      confirmLabel: confirmLabel,
      destructive: destructive,
      extra: extra,
      busyText: busyText,
      onSubmit: onSubmit,
    ),
  );
  return done ?? false;
}

class PasswordPrompt extends StatefulWidget {
  const PasswordPrompt({
    super.key,
    required this.title,
    this.message,
    required this.confirmLabel,
    this.destructive = false,
    this.extra,
    this.busyText,
    required this.onSubmit,
  });

  final String title;
  final String? message;
  final String confirmLabel;
  final bool destructive;
  final Widget? extra;
  final String? busyText;
  final Future<void> Function(String password) onSubmit;

  @override
  State<PasswordPrompt> createState() => _PasswordPromptState();
}

class _PasswordPromptState extends State<PasswordPrompt> {
  final _password = TextEditingController();
  bool _busy = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _password.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _password.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_busy || _password.text.isEmpty) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await widget.onSubmit(_password.text);
    } on Object catch (e) {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = passwordErrorText(e);
        });
      }
      return;
    }
    if (mounted) Navigator.pop(context, true);
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final ready = !_busy && _password.text.isNotEmpty;
    final confirm = Text(widget.confirmLabel);
    return PopScope(
      canPop: !_busy,
      child: AlertDialog(
        title: Text(widget.title),
        content: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (widget.message case final m?) ...[
                Text(m),
                const SizedBox(height: 16),
              ],
              if (widget.extra case final x?) ...[
                Align(alignment: AlignmentDirectional.centerStart, child: x),
                const SizedBox(height: 16),
              ],
              TextField(
                key: const ValueKey('password-field'),
                controller: _password,
                enabled: !_busy,
                autofocus: true,
                obscureText: true,
                autocorrect: false,
                enableSuggestions: false,
                autofillHints: const [AutofillHints.password],
                textInputAction: TextInputAction.done,
                onSubmitted: (_) => _submit(),
                decoration: const InputDecoration(
                  labelText: 'Password',
                  border: OutlineInputBorder(),
                ),
              ),
              if (_busy && widget.busyText != null)
                Padding(
                  padding: const EdgeInsets.only(top: 16),
                  child: Semantics(
                    liveRegion: true,
                    child: Row(
                      children: [
                        const SizedBox.square(
                          dimension: 20,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        ),
                        const SizedBox(width: 12),
                        Expanded(child: Text(widget.busyText!)),
                      ],
                    ),
                  ),
                ),
              if (_error case final e?) InlineError(e),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: _busy ? null : () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          if (widget.destructive)
            FilledButton(
              style: destructiveStyle(scheme),
              onPressed: ready ? _submit : null,
              child: confirm,
            )
          else
            FilledButton(onPressed: ready ? _submit : null, child: confirm),
        ],
      ),
    );
  }
}

/// A confirmation: [title], [message], [extra] under it, Cancel and
/// [confirmLabel] ([destructive]: in the error colours). Resolves to true
/// when confirmed.
Future<bool> confirm(
  BuildContext context, {
  required String title,
  required String message,
  required String confirmLabel,
  bool destructive = false,
  Widget? extra,
}) async {
  final sure = await showDialog<bool>(
    context: context,
    builder: (context) {
      final scheme = Theme.of(context).colorScheme;
      return AlertDialog(
        title: Text(title),
        content: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(message),
              if (extra != null) ...[const SizedBox(height: 16), extra],
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            style: destructive ? destructiveStyle(scheme) : null,
            onPressed: () => Navigator.pop(context, true),
            child: Text(confirmLabel),
          ),
        ],
      );
    },
  );
  return sure ?? false;
}
