// Settings → Account and devices. Account: the email (and whether it is
// confirmed), Change password, Sign out, Sign out and remove this device's
// data, Delete account. Devices: the account's devices and tokens, Create
// token, and a setup code for another device. Encryption key: show,
// replace, cancel a pending replacement. Taskwarrior: Set up Taskwarrior.
// The port of the web's `AccountDialog.tsx`, `DevicesPanel.tsx` and
// `TaskwarriorPanel.tsx`, copy included.

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../account/account_service.dart';
import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../../state/sync_controller.dart';
import '../../util/date_labels.dart';
import '../common/copy_secret.dart';
import '../common/inline_error.dart';
import '../common/note_box.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';
import '../settings/export.dart';
import '../theme.dart';
import 'change_password_screen.dart'
    show
        PasswordChanged,
        passwordChangedText,
        taskwarriorSignedOutByPasswordText;
import 'key_panel.dart';
import 'pair_panel.dart';
import 'password_prompt.dart';
import 'token_screen.dart' show scopesText, tokenExpiryText;

/// The confirmation of removing this device's data; [pendingKey]: the device
/// holds an unfinished replacement's key.
String removeDataMessage(bool pendingKey) {
  const tasks =
      "Tasks that haven't synced are lost. Export them first if you need "
      'them.';
  return pendingKey
      ? '$tasks This device also holds the new key of an unfinished key '
            'replacement: removing the data loses it.'
      : tasks;
}

/// Asks to remove this device's tasks and key (Export first), then signs
/// out with the data removed: the app shows Welcome. [confirmLabel]: the
/// button's words. Errors are a snackbar.
Future<void> removeDeviceData(
  BuildContext context, {
  required bool pendingKey,
  required String confirmLabel,
}) async {
  final scope = VelvetScope.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final sure = await confirm(
    context,
    title: "Remove this device's tasks and key?",
    message: removeDataMessage(pendingKey),
    confirmLabel: confirmLabel,
    destructive: true,
    extra: const ExportButton(),
  );
  if (!sure) return;
  try {
    await scope.accounts.signOut(removeData: true);
  } on Object catch (e) {
    showNote(messenger, passwordErrorText(e));
  }
}

/// Sends the confirmation email again, then says where it went.
class ResendEmail extends StatefulWidget {
  const ResendEmail({
    super.key,
    required this.email,
    this.label = 'Resend the email',
  });

  final String email;
  final String label;

  @override
  State<ResendEmail> createState() => _ResendEmailState();
}

class _ResendEmailState extends State<ResendEmail> {
  bool _sending = false;
  bool _sent = false;
  String? _error;

  Future<void> _resend() async {
    final accounts = VelvetScope.of(context).accounts;
    setState(() {
      _sending = true;
      _error = null;
    });
    try {
      await accounts.verifyResend();
      if (mounted) setState(() => _sent = true);
    } on Object catch (e) {
      if (mounted) setState(() => _error = passwordErrorText(e));
    } finally {
      if (mounted) setState(() => _sending = false);
    }
  }

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    mainAxisSize: MainAxisSize.min,
    children: [
      if (_sent)
        Semantics(
          liveRegion: true,
          child: Text('We sent a new link to ${widget.email}.'),
        )
      else
        OutlinedButton(
          onPressed: _sending ? null : _resend,
          child: Text(widget.label),
        ),
      if (_error case final e?) InlineError(e),
    ],
  );
}

class AccountScreen extends StatefulWidget {
  const AccountScreen({super.key});

  @override
  State<AccountScreen> createState() => _AccountScreenState();
}

class _AccountScreenState extends State<AccountScreen> {
  AccountState? _account;
  MeDto? _me;

  /// The server refuses `me` until the address is confirmed.
  bool _meUnconfirmed = false;
  ServerInfoDto? _info;
  String? _error;

  List<SessionInfoDto>? _sessions;
  String? _devicesError;

  /// Bumped after a password change: it ends a shown setup code.
  int _pairKey = 0;

  /// Bumped after a key replacement: the account's client id changed.
  int _keyVersion = 0;

  /// A password change signed Taskwarrior out.
  bool _taskwarriorOut = false;

  /// Signing out or deleting from here: this screen leaves by itself.
  bool _leaving = false;

  SyncController? _sync;
  AppSettings? _settings;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _load());
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final scope = VelvetScope.of(context);
    if (scope.sync != _sync) {
      _sync?.removeListener(_changed);
      _sync = scope.sync..addListener(_changed);
    }
    if (scope.settings != _settings) {
      _settings?.removeListener(_changed);
      _settings = scope.settings..addListener(_changed);
    }
  }

  @override
  void dispose() {
    _sync?.removeListener(_changed);
    _settings?.removeListener(_changed);
    super.dispose();
  }

  /// Signed out while open (by the server, a revoke elsewhere): nothing here
  /// works any more, so back to Settings, which says so.
  void _changed() {
    if (!mounted || _leaving) return;
    final signedOut =
        _settings?.mode != DeviceMode.synced ||
        _sync?.status == SyncStatus.signedOut;
    final route = ModalRoute.of(context);
    if (signedOut && (route?.isCurrent ?? false)) {
      _leaving = true;
      unawaited(_leave());
    }
  }

  bool get _unconfirmed =>
      _meUnconfirmed ||
      (_me != null && !_me!.emailVerified && _info?.emailConfirmation == true);

  Future<void> _load() async {
    if (!mounted) return;
    final accounts = VelvetScope.of(context).accounts;
    try {
      final a = await accounts.account();
      if (!mounted || a == null) return;
      setState(() => _account = a);
      unawaited(
        accounts
            .serverInfo(a.server)
            .then((i) {
              if (mounted) setState(() => _info = i);
            })
            .catchError((Object _) {}),
      );
      try {
        final m = await accounts.me();
        if (mounted) {
          setState(() {
            _me = m;
            _meUnconfirmed = false;
          });
        }
      } on VelvetException catch (e) {
        if (e.kind != 'email_unconfirmed') rethrow;
        if (mounted) setState(() => _meUnconfirmed = true);
      }
    } on Object catch (e) {
      if (mounted) setState(() => _error = passwordErrorText(e));
    }
    if (!_unconfirmed) await _loadDevices();
  }

  Future<void> _loadDevices() async {
    if (!mounted) return;
    try {
      final list = await VelvetScope.of(context).accounts.sessions();
      // This device first, then the most recently used.
      list.sort((a, b) {
        if (a.current != b.current) return a.current ? -1 : 1;
        return b.lastUsedMs.compareTo(a.lastUsedMs);
      });
      if (mounted) {
        setState(() {
          _sessions = list;
          _devicesError = null;
        });
      }
    } on VelvetException catch (e) {
      // Unconfirmed (found out before the screen knew): the section says so.
      if (e.kind == 'email_unconfirmed') return;
      if (mounted) setState(() => _devicesError = passwordErrorText(e));
    } on Object catch (e) {
      if (mounted) setState(() => _devicesError = passwordErrorText(e));
    }
  }

  /// After a key replacement: the client id and the devices changed.
  void _keyReplaced() {
    setState(() => _keyVersion++);
    unawaited(_load());
  }

  Future<void> _changePassword() async {
    final messenger = ScaffoldMessenger.of(context);
    final email = _me?.email ?? _account?.email ?? '';
    final r = await context.push<PasswordChanged>(
      '/settings/account/password',
      extra: email,
    );
    if (r == null || !mounted) return;
    showNote(messenger, passwordChangedText(r.signedOut));
    setState(() {
      _pairKey++;
      _taskwarriorOut = r.taskwarrior;
    });
    unawaited(_loadDevices());
  }

  Future<void> _signOut() async {
    final accounts = VelvetScope.of(context).accounts;
    final messenger = ScaffoldMessenger.of(context);
    final sure = await confirm(
      context,
      title: 'Sign out of this device?',
      message:
          'Your tasks and key stay here, so signing back in needs only your '
          'password.',
      confirmLabel: 'Sign out',
    );
    if (!sure || !mounted) return;
    _leaving = true;
    try {
      await accounts.signOut(removeData: false);
    } on Object catch (e) {
      _leaving = false;
      showNote(messenger, passwordErrorText(e));
      return;
    }
    await _leave();
  }

  Future<void> _remove() async {
    // The app goes to Welcome by itself.
    _leaving = true;
    await removeDeviceData(
      context,
      pendingKey: _account?.pendingKey ?? false,
      confirmLabel: 'Sign out and remove data',
    );
    if (mounted && VelvetScope.of(context).settings.mode == DeviceMode.synced) {
      _leaving = false;
    }
  }

  Future<void> _delete() async {
    final accounts = VelvetScope.of(context).accounts;
    _leaving = true;
    final ok = await showPasswordPrompt(
      context,
      title: 'Delete account?',
      message:
          "The server's copy of every task is deleted. This device keeps its "
          'tasks, on this device only. Export them first if you want a copy.',
      confirmLabel: 'Delete account',
      destructive: true,
      extra: const ExportButton(),
      onSubmit: accounts.deleteAccount,
    );
    if (!ok) {
      _leaving = false;
      return;
    }
    await _leave();
  }

  /// Back to Settings. The mode may just have changed: the router re-reads
  /// its location after that, which would bring back a page popped before
  /// it, so the pop waits for the frame.
  Future<void> _leave() async {
    await WidgetsBinding.instance.endOfFrame;
    if (mounted) Navigator.of(context).pop();
  }

  Future<void> _revoke(SessionInfoDto s) async {
    final accounts = VelvetScope.of(context).accounts;
    final sure = await confirm(
      context,
      title: 'Sign ${s.name} out?',
      message: s.kind == 'token'
          ? 'The token stops working at once.'
          : 'It stops syncing until it signs in again. Its tasks stay on it.',
      confirmLabel: 'Sign out',
      destructive: true,
    );
    if (!sure || !mounted) return;
    try {
      await accounts.revokeSession(s.id.toInt());
    } on Object catch (e) {
      if (mounted) setState(() => _devicesError = passwordErrorText(e));
    }
    await _loadDevices();
  }

  Future<void> _createToken() async {
    final made = await context.push<bool>('/settings/account/token');
    if (made == true) await _loadDevices();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final page = cardColor(scheme);
    return Scaffold(
      backgroundColor: page,
      appBar: AppBar(
        backgroundColor: page,
        title: const Text('Account and devices'),
      ),
      // Not a lazy ListView: it drops the panels scrolled out of view, as
      // when the keyboard opens for a password prompt, and their state (the
      // new key's words, the Taskwarrior settings) and the answer to the
      // prompt go with them.
      body: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 32),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ..._accountSection(context),
            ..._devicesSection(context),
            _Header('Encryption key'),
            // Keyed: the device rows above come and go (a replacement revokes
            // tokens), and KeyPanel holds the new words in its state.
            KeyPanel(
              key: const ValueKey('key-panel'),
              ready: _account != null && (_me != null || _meUnconfirmed),
              confirmed: !_unconfirmed,
              onReplaced: _keyReplaced,
            ),
            _Header('Taskwarrior'),
            // A key replacement or a password change can sign the shown token
            // out: a new key drops its settings.
            _TaskwarriorPanel(
              key: ValueKey('$_keyVersion-$_pairKey'),
              ready: _account != null && (_me != null || _meUnconfirmed),
              confirmed: !_unconfirmed,
              notice: _taskwarriorOut
                  ? taskwarriorSignedOutByPasswordText
                  : null,
              onSetUp: () {
                setState(() => _taskwarriorOut = false);
                unawaited(_loadDevices());
              },
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _accountSection(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final email = _me?.email ?? _account?.email ?? '';
    final danger = TextButton.styleFrom(foregroundColor: scheme.error);
    return [
      _Header('Account'),
      Text.rich(
        TextSpan(
          text: email,
          children: [
            if (_unconfirmed)
              TextSpan(
                text: ' (not confirmed)',
                style: TextStyle(color: scheme.onSurfaceVariant),
              ),
          ],
        ),
        style: Theme.of(context).textTheme.bodyLarge,
      ),
      if (_unconfirmed) ...[
        const SizedBox(height: 8),
        ResendEmail(email: email, label: 'Resend'),
      ],
      if (_error case final e?) InlineError(e),
      const SizedBox(height: 12),
      Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          OutlinedButton(
            onPressed: _account == null ? null : _changePassword,
            child: const Text('Change password'),
          ),
          OutlinedButton(onPressed: _signOut, child: const Text('Sign out')),
        ],
      ),
      const SizedBox(height: 4),
      Wrap(
        spacing: 8,
        runSpacing: 0,
        children: [
          TextButton(
            style: danger,
            onPressed: _remove,
            child: const Text("Sign out and remove this device's data"),
          ),
          TextButton(
            style: danger,
            onPressed: _account == null ? null : _delete,
            child: const Text('Delete account'),
          ),
        ],
      ),
    ];
  }

  List<Widget> _devicesSection(BuildContext context) {
    final scope = VelvetScope.of(context);
    final muted = TextStyle(
      color: Theme.of(context).colorScheme.onSurfaceVariant,
    );
    final now = scope.clock.now().millisecondsSinceEpoch;
    final list = _sessions;
    return [
      _Header('Devices'),
      if (_unconfirmed)
        Text('Confirm your email to add devices and tokens.', style: muted),
      if (list != null && !_unconfirmed)
        for (final s in list)
          ListTile(
            contentPadding: EdgeInsets.zero,
            title: Text(s.current ? '${s.name} · This device' : s.name),
            subtitle: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  '${s.kind == 'token' ? 'Token' : 'Device'} · Last used '
                  '${relativeTime(s.lastUsedMs.toInt(), now, tz.local)} · '
                  'Created ${fullDate(s.createdMs.toInt(), tz.local)}',
                ),
                if (s.kind == 'token')
                  Text(
                    '${scopesText(s.scopes)} · '
                    '${tokenExpiryText(s.expiresMs?.toInt(), tz.local)}',
                  ),
              ],
            ),
            trailing: s.current
                ? null
                : TextButton(
                    style: TextButton.styleFrom(
                      foregroundColor: Theme.of(context).colorScheme.error,
                    ),
                    onPressed: () => _revoke(s),
                    child: const Text('Revoke'),
                  ),
          ),
      if (_devicesError case final e?) InlineError(e),
      const SizedBox(height: 8),
      Align(
        alignment: AlignmentDirectional.centerStart,
        child: OutlinedButton(
          onPressed: _account == null || _unconfirmed ? null : _createToken,
          child: const Text('Create token'),
        ),
      ),
      _Header('Set up another device'),
      PairPanel(
        key: ValueKey(_pairKey),
        onHidden: () => unawaited(_loadDevices()),
        disabled: _unconfirmed,
      ),
    ];
  }
}

class _Header extends StatelessWidget {
  const _Header(this.title);
  final String title;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 24, bottom: 8),
    child: Semantics(
      header: true,
      child: Text(
        title,
        style: Theme.of(context).textTheme.titleSmall?.copyWith(
          color: Theme.of(context).colorScheme.primary,
        ),
      ),
    ),
  );
}

/// Settings → Account and devices → Taskwarrior: Set up Taskwarrior (behind
/// the password) makes a token named Taskwarrior and shows Taskwarrior's
/// three settings for it, each with Copy, and Hide. The settings (the key
/// among them) live only in this widget's state while shown: Hide and
/// leaving the screen (dispose) drop them. [ready]: the account and `me` are
/// known; [confirmed]: the address is confirmed (the server refuses the
/// password check until it is). [notice]: a line above the button
/// (Taskwarrior was signed out). [onSetUp] runs after a token was made (the
/// devices list changed).
class _TaskwarriorPanel extends StatefulWidget {
  const _TaskwarriorPanel({
    super.key,
    required this.ready,
    required this.confirmed,
    required this.notice,
    required this.onSetUp,
  });

  final bool ready;
  final bool confirmed;
  final String? notice;
  final VoidCallback onSetUp;

  @override
  State<_TaskwarriorPanel> createState() => _TaskwarriorPanelState();
}

class _TaskwarriorPanelState extends State<_TaskwarriorPanel> {
  TaskwarriorSettingsDto? _shown;

  @override
  void dispose() {
    // The key goes with the state.
    _shown = null;
    super.dispose();
  }

  Future<void> _setUp() async {
    final accounts = VelvetScope.of(context).accounts;
    TaskwarriorSettingsDto? settings;
    final ok = await showPasswordPrompt(
      context,
      title: 'Set up Taskwarrior',
      confirmLabel: 'Set up',
      onSubmit: (password) async =>
          settings = (await accounts.setUpTaskwarrior(password)).settings,
    );
    if (!ok || settings == null || !mounted) return;
    setState(() => _shown = settings);
    widget.onSetUp();
  }

  @override
  Widget build(BuildContext context) {
    final shown = _shown;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          'Use Taskwarrior 3 with this account. Needs Taskwarrior 3.6 or later. '
          'Setting it up adds a device named Taskwarrior, which you can sign out '
          'from the devices list.',
          style: TextStyle(
            color: Theme.of(context).colorScheme.onSurfaceVariant,
          ),
        ),
        if (widget.notice case final n? when shown == null) NoteBox(text: n),
        const SizedBox(height: 8),
        if (shown == null)
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: OutlinedButton(
              onPressed: widget.ready && widget.confirmed ? _setUp : null,
              child: const Text('Set up Taskwarrior'),
            ),
          )
        else ...[
          const Text('Add these lines to your taskrc, then run task sync:'),
          const SizedBox(height: 4),
          _Setting(name: 'sync.server.url', value: shown.serverUrl),
          _Setting(name: 'sync.server.client_id', value: shown.clientId),
          _Setting(
            name: 'sync.encryption_secret',
            value: shown.encryptionSecret,
          ),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: TextButton(
              onPressed: () => setState(() => _shown = null),
              child: const Text('Hide'),
            ),
          ),
        ],
      ],
    );
  }
}

/// One Taskwarrior setting: its name, its value and Copy. Each holds the
/// token or the key, so Copy marks it sensitive ([copySecret]).
class _Setting extends StatelessWidget {
  const _Setting({required this.name, required this.value});
  final String name;
  final String value;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 4),
    child: Row(
      children: [
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(name, style: Theme.of(context).textTheme.labelLarge),
              SelectableText(value),
            ],
          ),
        ),
        CopyButton(key: ValueKey('copy-$name'), text: value, secret: true),
      ],
    ),
  );
}
