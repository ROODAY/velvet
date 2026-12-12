// Create token: a name, scopes (`sync` always), an expiry; then the token,
// shown once, with the settings an agent needs besides the key. The port of
// the web's `TokenDialog.tsx` and `devices.ts`, copy included. The token
// lives only in this screen's state: leaving drops it. Pops with true once a
// token exists (the device list has a new row).

import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../account/account_service.dart' show CreatedToken;
import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../common/copy_secret.dart';
import '../common/inline_error.dart';
import '../common/note_box.dart';
import '../scope.dart';
import '../theme.dart';
import 'password_prompt.dart' show passwordErrorText;

const pairScopeText =
    'A token with pair can set up devices, which is as strong as a device.';

/// A token's scopes, in the server's order, each with its line. `sync` is
/// always included.
const tokenScopes = [
  (scope: 'sync', line: 'Sync tasks and register for push. Always included.'),
  (scope: 'account:read', line: 'See the account and its devices and tokens.'),
  (scope: 'devices:write', line: 'Sign out other devices and tokens.'),
  (
    scope: 'tokens:write',
    line: "Create tokens, with at most this token's own scopes.",
  ),
  (scope: 'pair', line: pairScopeText),
  (scope: 'taskwarrior', line: 'Turn Allow Taskwarrior on or off.'),
];

/// A token's scopes in [tokenScopes]' order (any other last),
/// comma-separated.
String scopesText(List<String> scopes) {
  int rank(String x) {
    final i = tokenScopes.indexWhere((s) => s.scope == x);
    return i == -1 ? tokenScopes.length : i;
  }

  return ([...scopes]..sort((a, b) => rank(a) - rank(b))).join(', ');
}

/// "Never expires" or "Expires Jan 31, 2027, 12:00 AM".
String tokenExpiryText(int? expiresMs, tz.Location loc) => expiresMs == null
    ? 'Never expires'
    : 'Expires ${fullDateTime(expiresMs, loc)}';

/// A token's name as the server takes it (trimmed, 1 to 100 characters), or
/// null.
String? tokenName(String name) {
  final n = name.trim();
  final len = n.runes.length;
  return len >= 1 && len <= 100 ? n : null;
}

/// What an agent sets besides the key (as `prio token create` prints it).
String agentEnv(CreatedToken t) => [
  'PRIO_SERVER=${t.server}',
  'PRIO_TOKEN=${t.token}',
  'PRIO_CLIENT_ID=${t.clientId}',
  'PRIO_KEY_FORMAT=${t.keyFormat}',
].join('\n');

String _ymd(DateTime d) =>
    '${d.year.toString().padLeft(4, '0')}-'
    '${d.month.toString().padLeft(2, '0')}-'
    '${d.day.toString().padLeft(2, '0')}';

class TokenScreen extends StatefulWidget {
  const TokenScreen({super.key});

  @override
  State<TokenScreen> createState() => _TokenScreenState();
}

class _TokenScreenState extends State<TokenScreen> {
  final _name = TextEditingController();
  final Set<String> _scopes = {'sync'};

  /// 'never', '30', '90' or 'date'.
  String _choice = 'never';
  DateTime? _date;
  bool _busy = false;
  String? _error;
  CreatedToken? _created;
  String _createdName = '';

  @override
  void initState() {
    super.initState();
    _name.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _name.dispose();
    _created = null;
    super.dispose();
  }

  TokenExpiryDto? get _expiry => switch (_choice) {
    'never' => const TokenExpiryDto.never(),
    '30' => const TokenExpiryDto.days(30),
    '90' => const TokenExpiryDto.days(90),
    _ => switch (_date) {
      // The core makes it the last day the token works, in this zone.
      final d? => TokenExpiryDto.through(date: _ymd(d), tz: tz.local.name),
      null => null,
    },
  };

  Future<void> _pickDate() async {
    final now = PrioScope.of(context).clock.now();
    final today = DateTime(now.year, now.month, now.day);
    final picked = await showDatePicker(
      context: context,
      initialDate: _date ?? today,
      firstDate: today,
      lastDate: DateTime(today.year + 10, 12, 31),
      helpText: 'It works through this day.',
    );
    if (picked != null && mounted) setState(() => _date = picked);
  }

  Future<void> _choose(String? choice) async {
    if (choice == null) return;
    setState(() => _choice = choice);
    if (choice == 'date' && _date == null) await _pickDate();
  }

  Future<void> _submit() async {
    final name = tokenName(_name.text);
    final expiry = _expiry;
    if (name == null || expiry == null) return;
    final accounts = PrioScope.of(context).accounts;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final t = await accounts.createToken(name, [
        for (final s in tokenScopes)
          if (_scopes.contains(s.scope)) s.scope,
      ], expiry);
      if (!mounted) return;
      setState(() {
        _created = t;
        _createdName = name;
      });
    } on Object catch (e) {
      if (mounted) setState(() => _error = passwordErrorText(e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  void _close() => Navigator.of(context).pop(_created != null);

  @override
  Widget build(BuildContext context) {
    final page = cardColor(Theme.of(context).colorScheme);
    return PopScope(
      // While Create runs, back doesn't leave (the token would be made but
      // never shown); once shown, back tells the list a token exists.
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && !_busy) _close();
      },
      child: Scaffold(
        backgroundColor: page,
        appBar: AppBar(
          backgroundColor: page,
          title: const Text('Create token'),
        ),
        body: _created == null ? _form(context) : _shown(context, _created!),
      ),
    );
  }

  Widget _form(BuildContext context) {
    final text = Theme.of(context).textTheme;
    final muted = Theme.of(context).colorScheme.onSurfaceVariant;
    final name = tokenName(_name.text);
    final ready = !_busy && name != null && _expiry != null;
    final date = _date;
    return ListView(
      padding: const EdgeInsets.fromLTRB(24, 8, 24, 24),
      children: [
        Text(
          'A token lets an agent or a script sync this account\'s tasks. It '
          'can do only what its scopes allow, and never change the password, '
          'replace the key or delete the account.',
          style: text.bodyMedium?.copyWith(color: muted),
        ),
        const SizedBox(height: 16),
        TextField(
          key: const ValueKey('token-name'),
          controller: _name,
          enabled: !_busy,
          autofocus: true,
          decoration: InputDecoration(
            labelText: 'Name',
            border: const OutlineInputBorder(),
            helperText: _name.text.isNotEmpty && name == null
                ? null
                : 'Such as the agent and where it runs.',
            errorText: _name.text.isNotEmpty && name == null
                ? '1 to 100 characters.'
                : null,
          ),
        ),
        const SizedBox(height: 16),
        Text('Scopes', style: text.titleSmall),
        for (final s in tokenScopes)
          CheckboxListTile(
            value: _scopes.contains(s.scope),
            onChanged: s.scope == 'sync' || _busy
                ? null
                : (v) => setState(() {
                    if (v ?? false) {
                      _scopes.add(s.scope);
                    } else {
                      _scopes.remove(s.scope);
                    }
                  }),
            title: Text(s.scope),
            subtitle: Text(s.line),
            controlAffinity: ListTileControlAffinity.leading,
            contentPadding: EdgeInsets.zero,
          ),
        const SizedBox(height: 8),
        Text('Expiry', style: text.titleSmall),
        RadioGroup<String>(
          groupValue: _choice,
          onChanged: (v) {
            if (!_busy) _choose(v);
          },
          child: Column(
            children: [
              for (final (value, label) in [
                ('never', 'No expiry'),
                ('30', '30 days'),
                ('90', '90 days'),
                ('date', 'A date'),
              ])
                RadioListTile<String>(
                  value: value,
                  title: Text(label),
                  contentPadding: EdgeInsets.zero,
                ),
            ],
          ),
        ),
        if (_choice == 'date')
          Row(
            children: [
              Expanded(
                child: Text(
                  date == null
                      ? 'No date chosen'
                      : 'Through ${mediumDateLabel(date.year, date.month, date.day)}',
                ),
              ),
              TextButton(
                onPressed: _busy ? null : _pickDate,
                child: const Text('Choose a date'),
              ),
            ],
          ),
        if (_error case final e?) InlineError(e),
        const SizedBox(height: 16),
        Row(
          mainAxisAlignment: MainAxisAlignment.end,
          children: [
            TextButton(
              onPressed: _busy ? null : _close,
              child: const Text('Cancel'),
            ),
            const SizedBox(width: 8),
            FilledButton(
              onPressed: ready ? _submit : null,
              child: const Text('Create'),
            ),
          ],
        ),
      ],
    );
  }

  Widget _shown(BuildContext context, CreatedToken t) {
    final label = Theme.of(context).textTheme.labelLarge;
    final env = agentEnv(t);
    return ListView(
      padding: const EdgeInsets.fromLTRB(24, 8, 24, 24),
      children: [
        Text(
          'Token $_createdName created. Give it to the agent with these '
          'settings.',
        ),
        const SizedBox(height: 16),
        Text('Token', style: label),
        SelectableText(t.token),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: CopyButton(
            key: const ValueKey('copy-token'),
            text: t.token,
            secret: true,
          ),
        ),
        const SizedBox(height: 8),
        Text('Agent settings', style: label),
        SelectableText(env),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: CopyButton(
            key: const ValueKey('copy-agent-settings'),
            text: env,
            secret: true,
          ),
        ),
        const SizedBox(height: 8),
        const Text('The agent also needs your encryption key as PRIO_KEY.'),
        const NoteBox(
          text: "This token can't be shown again after you close this.",
          warning: true,
        ),
        Align(
          alignment: AlignmentDirectional.centerEnd,
          child: FilledButton(onPressed: _close, child: const Text('Done')),
        ),
      ],
    );
  }
}
