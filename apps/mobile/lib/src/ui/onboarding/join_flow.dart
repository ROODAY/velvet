import 'dart:async';

import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../../state/sync_controller.dart'
    show historyMismatchText, unknownAccountText;
import '../scope.dart';
import 'mismatch_choices.dart';
import 'pairing.dart';
import '../theme.dart';

/// Where the join is. The key is only ever held in [_JoinFlowState._key].
enum _Step { enterKey, confirmServer }

/// The join copy, also the web's.
const joiningText =
    'Downloading your tasks… This can take a few seconds for a large account.';

/// Join with an existing key: scan or paste it (or a `prio://join` link),
/// give the server (filled from the link or key while empty), check, ask
/// what to do with this device's tasks when both sides have some, join, and
/// only then store the key and server.
class JoinFlow extends StatefulWidget {
  const JoinFlow({super.key});

  @override
  State<JoinFlow> createState() => _JoinFlowState();
}

class _JoinFlowState extends State<JoinFlow> {
  final _text = TextEditingController();
  final _serverText = TextEditingController();
  _Step _step = _Step.enterKey;
  CheckedKey? _key;

  /// The normalized server, set with [_key].
  String? _server;
  String? _error;

  /// What the error's Retry button repeats; null when there is no Retry.
  Future<void> Function()? _retry;
  String? _busy;
  bool _started = false;
  late bool _fromWelcome;

  // Remembered so a retry after a failed join repeats the same choice.
  bool _checked = false;
  JoinModeDto? _mode;

  /// A same-account join hit `history_mismatch`: the two-way offer is shown.
  bool _mismatch = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!_started) {
      _started = true;
      _fromWelcome = PrioScope.of(context).settings.mode == DeviceMode.welcome;
    }
  }

  @override
  void dispose() {
    _text.dispose();
    _serverText.dispose();
    super.dispose();
  }

  /// Validates [raw] and the server field, filling the field from the link
  /// or key while it is empty, and moves to the server confirmation.
  void _validate(String raw) {
    final scope = PrioScope.of(context);
    try {
      final checked = checkPastedKey(scope.engine, raw);
      final found = checked.server;
      if (_serverText.text.trim().isEmpty && found != null) {
        _serverText.text = found;
      }
      if (_text.text != checked.key) _text.text = checked.key;
      final server = checkServerField(scope.engine, _serverText.text);
      setState(() {
        _key = checked;
        _server = server;
        _step = _Step.confirmServer;
        _error = null;
        _retry = null;
        _checked = false;
        _mode = null;
      });
    } on NotAKey catch (e) {
      setState(() {
        _error = e.message;
        _retry = null;
      });
    } on BadServer catch (e) {
      setState(() {
        _error = e.message;
        _retry = null;
      });
    }
  }

  Future<void> _scan() async {
    final scope = PrioScope.of(context);
    final scanned = await scope.io.scanQr(context);
    if (!mounted || scanned == null) return;
    _text.text = scanned;
    _validate(scanned);
  }

  String _failure(Object e) {
    if (e is PrioException) {
      return switch (e.kind) {
        'sync_unreachable' =>
          "Couldn't reach the sync server. Check your connection, then try "
              'again.',
        'sync_rejected' => 'The sync server rejected this key.',
        'unknown_account' => unknownAccountText,
        'history_mismatch' => historyMismatchText,
        // The core's words name the server only, never a key.
        'upload_pending' => e.message,
        _ => "Couldn't join. Try again.",
      };
    }
    return "Couldn't join. Try again.";
  }

  /// Step 3 onwards: check, maybe ask, join, store.
  Future<void> _check() async {
    final key = _key!.key;
    final server = _server!;
    final scope = PrioScope.of(context);
    setState(() {
      _busy = 'Checking your key…';
      _error = null;
      _retry = null;
      _mismatch = false;
    });
    final JoinCheckDto check;
    try {
      check = await scope.engine.checkJoin(
        server,
        key,
        scope.settings.lastClientId,
      );
    } on Object catch (e) {
      if (!mounted) return;
      setState(() {
        _busy = null;
        _error = _failure(e);
        _retry = _check;
      });
      return;
    }
    if (!mounted) return;
    JoinModeDto? mode;
    if (check.ask) {
      mode = await _askMode();
      if (!mounted) return;
      if (mode == null) {
        setState(() => _busy = null); // cancelled: nothing stored
        return;
      }
    }
    _checked = true;
    _mode = mode;
    await _join();
  }

  Future<void> _join() async {
    final key = _key!.key;
    final server = _server!;
    final scope = PrioScope.of(context);
    final mode = _mode;
    final lastClientId = scope.settings.lastClientId;
    setState(() {
      _busy = joiningText;
      _error = null;
      _retry = null;
    });
    var ok = false;
    Object? failure;
    try {
      await scope.sync.holdForJoin(() async {
        await scope.engine.join(server, key, lastClientId, mode);
        await storeKey(scope, key, server);
      });
      ok = true;
    } on Object catch (e) {
      failure = e;
    }
    if (!mounted) return;
    if (ok) {
      unawaited(finishPairing(context, scope, _fromWelcome));
      return;
    }
    // The same account's history differs on this server: offer the
    // Settings choices (the core runs the mode on the next join).
    final mismatch =
        mode == null &&
        failure is PrioException &&
        failure.kind == 'history_mismatch';
    final error = _failure(failure!);
    setState(() {
      _busy = null;
      _error = error;
      _mismatch = mismatch;
      _retry = mismatch ? null : (_checked ? _join : _check);
    });
  }

  /// A choice from [MismatchChoices]: join again with it.
  void _chooseAfterMismatch(JoinModeDto mode) {
    setState(() => _mismatch = false);
    _checked = true;
    _mode = mode;
    _join();
  }

  /// The three-way question, with the extra confirmation for KeepLocal.
  /// Null when cancelled. The last choice stays selected between rounds.
  Future<JoinModeDto?> _askMode() async {
    var choice = JoinModeDto.merge;
    while (true) {
      final picked = await showDialog<JoinModeDto>(
        context: context,
        builder: (_) => _AskDialog(initial: choice),
      );
      if (picked == null || !mounted) return null;
      choice = picked;
      if (picked != JoinModeDto.keepLocal) return picked;
      final sure = await showDialog<bool>(
        context: context,
        builder: (_) => const _ReplaceServerDialog(),
      );
      if (sure == true) return picked;
      if (!mounted) return null;
    }
  }

  @override
  Widget build(BuildContext context) {
    final busy = _busy != null;
    // Leaving mid-join would store the key with nobody left to turn sync on.
    return PopScope(canPop: !busy, child: _page(busy));
  }

  Widget _page(bool busy) {
    return Scaffold(
      backgroundColor: cardColor(Theme.of(context).colorScheme),
      appBar: AppBar(title: const Text('Join with existing key')),
      body: SafeArea(
        child: ListView(
          padding: const EdgeInsets.all(24),
          children: [
            if (_step == _Step.enterKey)
              ..._enterKey(busy)
            else
              ..._confirm(busy),
            if (_busy != null)
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: Row(
                  children: [
                    if (_busy == joiningText) ...[
                      const SizedBox.square(
                        dimension: 20,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      ),
                      const SizedBox(width: 12),
                    ],
                    Expanded(
                      child: Semantics(liveRegion: true, child: Text(_busy!)),
                    ),
                  ],
                ),
              ),
            if (_error != null) InlineError(_error!),
            if (_mismatch)
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: MismatchChoices(
                  busy: busy,
                  onChoose: _chooseAfterMismatch,
                ),
              ),
            if (_retry != null)
              Align(
                alignment: Alignment.centerLeft,
                child: TextButton(
                  onPressed: _retry,
                  child: const Text('Retry'),
                ),
              ),
          ],
        ),
      ),
    );
  }

  List<Widget> _enterKey(bool busy) => [
    const Text(
      'Paste the sync key or join link from your other device or the Prio '
      'command line, or scan the QR code from Prio Settings.',
    ),
    const SizedBox(height: 16),
    TextField(
      controller: _text,
      minLines: 3,
      maxLines: 5,
      autocorrect: false,
      enableSuggestions: false,
      style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
      decoration: const InputDecoration(
        labelText: 'Sync key',
        border: OutlineInputBorder(),
      ),
    ),
    const SizedBox(height: 16),
    TextField(
      key: const ValueKey('join-server-field'),
      controller: _serverText,
      keyboardType: TextInputType.url,
      autocorrect: false,
      enableSuggestions: false,
      decoration: const InputDecoration(
        labelText: 'Server address',
        border: OutlineInputBorder(),
      ),
    ),
    const SizedBox(height: 12),
    Row(
      children: [
        OutlinedButton.icon(
          onPressed: _scan,
          icon: const Icon(Icons.qr_code_scanner),
          label: const Text('Scan QR code'),
        ),
        const Spacer(),
        FilledButton(
          onPressed: () => _validate(_text.text),
          child: const Text('Continue'),
        ),
      ],
    ),
  ];

  List<Widget> _confirm(bool busy) => [
    const Text('This device will sync with'),
    const SizedBox(height: 8),
    SelectableText(
      _server!,
      key: const ValueKey('join-server-url'),
      style: Theme.of(context).textTheme.titleMedium,
    ),
    const SizedBox(height: 24),
    Row(
      mainAxisAlignment: MainAxisAlignment.end,
      children: [
        TextButton(
          onPressed: busy
              ? null
              : () => setState(() {
                  _step = _Step.enterKey;
                  _mismatch = false;
                  _key = null;
                  _server = null;
                  _error = null;
                  _retry = null;
                }),
          child: const Text('Back'),
        ),
        const SizedBox(width: 8),
        FilledButton(
          onPressed: busy ? null : _check,
          child: const Text('Join'),
        ),
      ],
    ),
  ];
}

class JoinChoice {
  const JoinChoice(this.mode, this.label, this.help);
  final JoinModeDto mode;
  final String label;
  final String help;
}

// The web's texts.
const joinChoices = [
  JoinChoice(JoinModeDto.merge, 'Merge', mergeHelp),
  JoinChoice(
    JoinModeDto.keepLocal,
    "Keep this device's tasks",
    'Replace the tasks on the server with this device\'s. Your other devices '
        'will lose their tasks the next time they sync.',
  ),
  JoinChoice(JoinModeDto.keepRemote, "Keep the server's tasks", keepServerHelp),
];

class _AskDialog extends StatefulWidget {
  const _AskDialog({required this.initial});
  final JoinModeDto initial;

  @override
  State<_AskDialog> createState() => _AskDialogState();
}

class _AskDialogState extends State<_AskDialog> {
  late JoinModeDto _choice = widget.initial;

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Text(
        'This key already has tasks. What should happen to the tasks on this '
        'device?',
      ),
      content: SingleChildScrollView(
        child: RadioGroup<JoinModeDto>(
          groupValue: _choice,
          onChanged: (v) => setState(() => _choice = v!),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              for (final c in joinChoices)
                RadioListTile<JoinModeDto>(
                  contentPadding: EdgeInsets.zero,
                  value: c.mode,
                  title: Text(c.label),
                  subtitle: Text(c.help),
                ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => Navigator.pop(context, _choice),
          child: const Text('Continue'),
        ),
      ],
    );
  }
}

class _ReplaceServerDialog extends StatelessWidget {
  const _ReplaceServerDialog();

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return AlertDialog(
      title: const Text('Replace the tasks on the server?'),
      content: const Text(
        "The tasks on the server will be removed and replaced with this "
        "device's. Your other devices will lose their tasks the next time "
        'they sync.',
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: const Text('Cancel'),
        ),
        FilledButton(
          style: FilledButton.styleFrom(
            backgroundColor: scheme.error,
            foregroundColor: scheme.onError,
          ),
          onPressed: () => Navigator.pop(context, true),
          child: const Text('Replace server tasks'),
        ),
      ],
    );
  }
}
