import 'dart:async';

import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../state/settings.dart';
import '../../state/sync_controller.dart'
    show historyMismatchText, unknownAccountText;
import '../scope.dart';
import 'key_display.dart';
import 'pairing.dart';
import '../theme.dart';

/// Create a new key: pick the server, see the key, then sync once. The key is
/// stored only after that first sync worked.
class CreateKeyScreen extends StatefulWidget {
  const CreateKeyScreen({super.key});

  @override
  State<CreateKeyScreen> createState() => _CreateKeyScreenState();
}

class _CreateKeyScreenState extends State<CreateKeyScreen> {
  final _url = TextEditingController();
  String? _key;

  /// The normalized server the key was created for.
  String? _server;
  bool _saved = false;
  bool _busy = false;
  String? _error;
  bool _canRetry = false;
  late bool _fromWelcome;
  bool _started = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Read once: storing the key changes the mode.
    if (!_started) {
      _started = true;
      _fromWelcome = PrioScope.of(context).settings.mode == DeviceMode.welcome;
    }
  }

  @override
  void dispose() {
    _url.dispose();
    super.dispose();
  }

  void _generate() {
    final scope = PrioScope.of(context);
    try {
      final server = checkServerField(scope.engine, _url.text);
      final key = scope.engine.generateKey(server);
      setState(() {
        _key = key;
        _server = server;
        _error = null;
        _canRetry = false;
        _saved = false;
      });
    } on BadServer catch (e) {
      setState(() => _error = e.message);
    } on PrioException {
      setState(() => _error = "That isn't a valid server address.");
    }
  }

  Future<void> _continue() async {
    final key = _key;
    final server = _server;
    if (key == null || server == null) return;
    final scope = PrioScope.of(context);
    setState(() {
      _busy = true;
      _error = null;
      _canRetry = false;
    });
    var ok = false;
    try {
      await scope.sync.holdForJoin(() async {
        await scope.engine.sync(server, key);
        await storeKey(scope, key, server);
      });
      ok = true;
    } on PrioException catch (e) {
      _error = switch (e.kind) {
        'sync_unreachable' =>
          "Couldn't reach the sync server. Check the address and your "
              'connection, then try again.',
        'sync_rejected' => 'The sync server rejected this key.',
        'unknown_account' => unknownAccountText,
        'history_mismatch' => historyMismatchText,
        // The core's words name the server only, never a key.
        'upload_pending' => e.message,
        _ => "Couldn't set up sync. Try again.",
      };
      _canRetry = true;
    } on Object {
      // Not the error text: it could reach a key through a platform error.
      _error = "Couldn't set up sync. Try again.";
      _canRetry = true;
    }
    if (!mounted) return;
    if (ok) {
      unawaited(finishPairing(context, scope, _fromWelcome));
      return;
    }
    setState(() => _busy = false);
  }

  @override
  Widget build(BuildContext context) {
    // Leaving mid-sync would store the key with nobody left to turn sync on.
    return PopScope(canPop: !_busy, child: _page());
  }

  Widget _page() {
    final key = _key;
    return Scaffold(
      backgroundColor: cardColor(Theme.of(context).colorScheme),
      appBar: AppBar(title: const Text('Create new key')),
      body: SafeArea(
        child: ListView(
          padding: const EdgeInsets.all(24),
          children: [
            if (key == null) ...[
              const Text(
                'Your tasks are encrypted with a key that only you hold. '
                'Choose the sync server to create it for.',
              ),
              const SizedBox(height: 16),
              TextField(
                controller: _url,
                keyboardType: TextInputType.url,
                autocorrect: false,
                decoration: const InputDecoration(
                  labelText: 'Server address',
                  border: OutlineInputBorder(),
                ),
              ),
              if (_error != null) InlineError(_error!),
              const SizedBox(height: 16),
              FilledButton(
                onPressed: _generate,
                child: const Text('Create key'),
              ),
            ] else ...[
              KeyDisplay(value: key),
              CheckboxListTile(
                contentPadding: EdgeInsets.zero,
                controlAffinity: ListTileControlAffinity.leading,
                value: _saved,
                onChanged: _busy ? null : (v) => setState(() => _saved = v!),
                title: const Text("I've saved it"),
              ),
              if (_busy)
                const Padding(
                  padding: EdgeInsets.symmetric(vertical: 8),
                  child: Text('Setting up sync…'),
                ),
              if (_error != null) InlineError(_error!),
              const SizedBox(height: 8),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  TextButton(
                    onPressed: _busy ? null : () => setState(() => _key = null),
                    child: const Text('Back'),
                  ),
                  const SizedBox(width: 8),
                  FilledButton(
                    onPressed: (!_saved || _busy) ? null : _continue,
                    child: Text(_canRetry ? 'Retry' : 'Continue'),
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}
