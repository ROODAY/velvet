import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../core/engine.dart';
import '../../state/settings.dart';
import '../scope.dart';

/// The default sync server for a new key.
const defaultServerUrl = 'https://prio.rooday.com/sync';

/// A key that passed [checkPastedKey].
class CheckedKey {
  const CheckedKey(this.key, this.url);
  final String key;
  final String url;
}

/// What to show when text isn't a usable sync key. Never contains the text.
class NotAKey implements Exception {
  const NotAKey(this.message);
  final String message;
}

const _notPrio = "That isn't a valid Prio sync key.";

/// Cleans [raw] (whitespace from a wrapped paste is dropped) and has the core
/// validate it. Throws [NotAKey]. Calls nothing else.
CheckedKey checkPastedKey(EngineApi engine, String raw) {
  final key = raw.replaceAll(RegExp(r'\s+'), '');
  if (!key.startsWith('prio1:') || key.length <= 'prio1:'.length) {
    throw const NotAKey(_notPrio);
  }
  try {
    return CheckedKey(key, engine.checkKey(key).url);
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

/// The key was accepted by the server: keep it and remember whose account it
/// is. Call inside `SyncController.holdForJoin`. Sync is turned on afterwards,
/// by [finishPairing].
Future<void> storeKey(PrioScope scope, String key) async {
  final id = scope.engine.keyClientId(key);
  await scope.keys.write(key);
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
