// Change password: the current one, the new one with the strength meter,
// and the account's other sessions, each ticked (a ticked one is signed
// out). The port of the web's `ChangePassword.tsx`, copy included. Pops with
// a [PasswordChanged]: how many sessions were signed out, and whether a
// Taskwarrior token was among them.

import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../account/account_service.dart' show hasTaskwarrior;
import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../common/inline_error.dart';
import '../scope.dart';
import '../theme.dart';
import 'password_prompt.dart' show passwordErrorText;
import 'strength_meter.dart';

/// "Password changed. N other devices and tokens were signed out."
String passwordChangedText(int n) => switch (n) {
  0 => 'Password changed.',
  1 => 'Password changed. 1 other device or token was signed out.',
  _ => 'Password changed. $n other devices and tokens were signed out.',
};

/// After a password change that signed a Taskwarrior token out (shown in the
/// Taskwarrior section).
const taskwarriorSignedOutByPasswordText =
    'Taskwarrior was signed out. Set it up again here.';

/// What [ChangePasswordScreen] pops with: how many sessions were signed out,
/// and whether a Taskwarrior token was among them.
typedef PasswordChanged = ({int signedOut, bool taskwarrior});

class ChangePasswordScreen extends StatefulWidget {
  const ChangePasswordScreen({super.key, required this.email});

  /// The account's email, for the strength meter.
  final String email;

  @override
  State<ChangePasswordScreen> createState() => _ChangePasswordScreenState();
}

class _ChangePasswordScreenState extends State<ChangePasswordScreen> {
  final _current = TextEditingController();
  final _next = TextEditingController();
  List<SessionInfoDto>? _others;
  final Set<int> _kept = {};
  bool _busy = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _current.addListener(() => setState(() {}));
    _next.addListener(() => setState(() {}));
    WidgetsBinding.instance.addPostFrameCallback((_) => _load());
  }

  Future<void> _load() async {
    if (!mounted) return;
    try {
      final list = await VelvetScope.of(context).accounts.sessions();
      if (mounted) {
        setState(() => _others = list.where((s) => !s.current).toList());
      }
    } on Object catch (e) {
      if (mounted) setState(() => _error = passwordErrorText(e));
    }
  }

  @override
  void dispose() {
    _current.dispose();
    _next.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    final others = _others;
    if (others == null) return;
    final revoked = [
      for (final s in others)
        if (!_kept.contains(s.id.toInt())) s,
    ];
    final revoke = [for (final s in revoked) s.id.toInt()];
    final accounts = VelvetScope.of(context).accounts;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      await accounts.changePassword(_current.text, _next.text, revoke);
    } on Object catch (e) {
      if (mounted) {
        setState(() {
          _busy = false;
          _error = passwordErrorText(e);
        });
      }
      return;
    }
    if (mounted) {
      Navigator.of(context).pop<PasswordChanged>((
        signedOut: revoke.length,
        taskwarrior: hasTaskwarrior(revoked),
      ));
    }
  }

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final page = cardColor(Theme.of(context).colorScheme);
    final others = _others;
    final now = scope.clock.now().millisecondsSinceEpoch;
    final ready =
        !_busy &&
        others != null &&
        _current.text.isNotEmpty &&
        longEnough(_next.text);
    return PopScope(
      canPop: !_busy,
      child: Scaffold(
        backgroundColor: page,
        appBar: AppBar(
          backgroundColor: page,
          title: const Text('Change password'),
        ),
        body: ListView(
          padding: const EdgeInsets.fromLTRB(24, 8, 24, 24),
          children: [
            TextField(
              key: const ValueKey('current-password'),
              controller: _current,
              enabled: !_busy,
              autofocus: true,
              obscureText: true,
              autocorrect: false,
              enableSuggestions: false,
              autofillHints: const [AutofillHints.password],
              textInputAction: TextInputAction.next,
              decoration: const InputDecoration(
                labelText: 'Current password',
                border: OutlineInputBorder(),
              ),
            ),
            const SizedBox(height: 16),
            TextField(
              key: const ValueKey('new-password'),
              controller: _next,
              enabled: !_busy,
              obscureText: true,
              autocorrect: false,
              enableSuggestions: false,
              autofillHints: const [AutofillHints.newPassword],
              decoration: const InputDecoration(
                labelText: 'New password',
                border: OutlineInputBorder(),
              ),
            ),
            const SizedBox(height: 8),
            StrengthMeter(password: _next.text, email: widget.email),
            if (others != null && others.isNotEmpty) ...[
              const SizedBox(height: 16),
              Text(
                'Sign out these devices and tokens:',
                style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
              ),
              for (final s in others)
                CheckboxListTile(
                  value: !_kept.contains(s.id.toInt()),
                  onChanged: _busy
                      ? null
                      : (v) => setState(() {
                          if (v ?? false) {
                            _kept.remove(s.id.toInt());
                          } else {
                            _kept.add(s.id.toInt());
                          }
                        }),
                  title: Text(
                    '${s.name}${s.kind == 'token' ? ' (token)' : ''}, last '
                    'used ${relativeTime(s.lastUsedMs.toInt(), now, tz.local)}',
                  ),
                  controlAffinity: ListTileControlAffinity.leading,
                  contentPadding: EdgeInsets.zero,
                ),
            ],
            if (_error case final e?) InlineError(e),
            const SizedBox(height: 16),
            Row(
              mainAxisAlignment: MainAxisAlignment.end,
              children: [
                TextButton(
                  onPressed: _busy ? null : () => Navigator.of(context).pop(),
                  child: const Text('Cancel'),
                ),
                const SizedBox(width: 8),
                FilledButton(
                  onPressed: ready ? _submit : null,
                  child: const Text('Change'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
