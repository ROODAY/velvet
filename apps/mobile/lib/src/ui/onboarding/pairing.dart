import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../core/engine.dart';
import '../../state/settings.dart';
import '../../util/join_link.dart';
import '../scope.dart';

/// A key that passed [checkPastedKey], and the server for the fill-in: the
/// link's, else the one the key was created on (null if neither is known).
class CheckedKey {
  const CheckedKey(this.key, this.server);
  final String key;
  final String? server;
}

/// What to show when text isn't a usable sync key. Never contains the text.
class NotAKey implements Exception {
  const NotAKey(this.message);
  final String message;
}

const _notPrio = "That isn't a valid Prio sync key.";

/// Reads [raw] as a sync key or a `prio://join` link (whitespace from a
/// wrapped paste is dropped) and has the core validate the key. Throws
/// [NotAKey]. Calls nothing else.
CheckedKey checkPastedKey(EngineApi engine, String raw) {
  final parsed = parseJoinInput(raw);
  final key = parsed?.key ?? '';
  if (!key.startsWith('prio1:') || key.length <= 'prio1:'.length) {
    throw const NotAKey(_notPrio);
  }
  try {
    final url = engine.checkKey(key).url;
    // A link's server is the other device's setting; a bare key only knows
    // the server it was created on.
    final fromLink = !raw.replaceAll(RegExp(r'\s+'), '').startsWith('prio1:');
    final server = fromLink ? parsed?.server : null;
    return CheckedKey(key, server ?? (url.isEmpty ? null : url));
  } on PrioException catch (e) {
    // "invalid input: invalid sync key: <reason>": show the reason unless it
    // could somehow hold key text.
    final reason = RegExp(
      r'invalid sync key: (.*)$',
      dotAll: true,
    ).firstMatch(e.message)?.group(1)?.trim();
    if (reason != null &&
        reason.isNotEmpty &&
        reason.length < 80 &&
        !reason.contains('prio1')) {
      throw NotAKey("That isn't a valid Prio sync key ($reason).");
    }
    throw const NotAKey(_notPrio);
  }
}

/// What to show when a server field isn't a usable address.
class BadServer implements Exception {
  const BadServer(this.message);
  final String message;
}

/// The normalized server in [text] (the core's rules). Throws [BadServer].
String checkServerField(EngineApi engine, String text) {
  if (text.trim().isEmpty) throw const BadServer('Enter the server address.');
  try {
    return engine.normalizeServer(text);
  } on PrioException catch (e) {
    final reason = RegExp(
      r'invalid server URL: (.*)$',
      dotAll: true,
    ).firstMatch(e.message)?.group(1)?.trim();
    throw BadServer(
      reason == null || reason.isEmpty
          ? "That isn't a valid server address."
          : "That isn't a valid server address ($reason).",
    );
  }
}

/// The key was accepted by [server]: keep both and remember whose account it
/// is. Call inside `SyncController.holdForJoin`. Sync is turned on afterwards,
/// by [finishPairing].
Future<void> storeKey(PrioScope scope, String key, String server) async {
  final id = scope.engine.keyClientId(key);
  // The flag that makes the device synced is set by [finishPairing].
  await scope.secrets.legacyKey.write(key, deferFlag: true);
  scope.settings.serverUrl = server;
  scope.settings.pendingUpload = false;
  // The join or first sync just talked to it.
  scope.settings.lastMoveCheck = scope.clock.now().millisecondsSinceEpoch;
  scope.settings.lastClientId = id;
  // The join or first sync just talked to the server.
  scope.sync.lastSynced = scope.clock.now();
}

/// Turns sync on and leaves Create / Join. From the welcome page that opens
/// Home; from Settings it goes back to Settings.
///
/// The mode changes the router's redirect, which re-reads the location a
/// moment later and would bring back a page popped just before. So from
/// Settings the page is popped first and the mode changes once that is done.
Future<void> finishPairing(
  BuildContext context,
  PrioScope scope,
  bool fromWelcome,
) async {
  final settings = scope.settings;
  if (fromWelcome) {
    settings.hasLegacyKey = true;
    settings.mode = DeviceMode.synced;
    scope.hooks.onLeftWelcome();
    context.go('/');
    return;
  }
  if (context.canPop()) {
    context.pop();
  } else {
    context.go('/');
  }
  await WidgetsBinding.instance.endOfFrame;
  settings.hasLegacyKey = true;
  settings.mode = DeviceMode.synced;
}

/// An error line under a field or a form: announced, in the error colour.
class InlineError extends StatelessWidget {
  const InlineError(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 12),
    child: Semantics(
      liveRegion: true,
      child: Text(
        text,
        style: TextStyle(color: Theme.of(context).colorScheme.error),
      ),
    ),
  );
}
