import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/engine.dart';
import '../platform/platform_info.dart';
import '../rust/api/types.dart';
import '../state/clock.dart';
import '../state/secret_store.dart';
import '../state/settings.dart';
import 'unified_push_port.dart';

/// What the Instant sync row shows.
enum InstantSyncState {
  /// The person turned it off.
  off,

  /// No push app is installed.
  noDistributor,

  /// Several push apps are installed and none is the default.
  choose,

  /// Registered with the server.
  on,

  /// It should work but doesn't right now.
  unavailable,

  /// Not shown: local-only, signed out, or a server without push.
  hidden,
}

/// How long a registration stays as it is before it is sent again.
const pushRefreshAfter = Duration(hours: 24);

/// `base64url` without padding, from either alphabet, as the server expects
/// the subscription keys. (The plugin documents base64url already.)
String base64UrlNoPad(String s) =>
    s.replaceAll('+', '-').replaceAll('/', '_').replaceAll('=', '');

/// Owns Instant sync on Android: picks a push distributor, registers the
/// endpoint with the server and keeps the row's state. A failure here never
/// touches sync, which still runs about every 15 minutes.
class PushService extends ChangeNotifier {
  PushService({
    required this.engine,
    required this.settings,
    required this.secrets,
    required this.platform,
    this.port = const PluginUnifiedPush(),
    this.clock = const Clock(),
    this.onForegroundPush,
    this.onBackgroundPush,
  });

  final EngineApi engine;
  final AppSettings settings;
  final SecretStore secrets;
  final PlatformInfo platform;
  final UnifiedPushPort port;
  final Clock clock;

  /// What a push does while the app is on screen: sync through the app's
  /// controller.
  final Future<void> Function()? onForegroundPush;

  /// What a push does when the app is not on screen.
  final Future<void> Function()? onBackgroundPush;

  /// The app sets this from its lifecycle: true while it is resumed.
  bool foreground = false;

  InstantSyncState _state = InstantSyncState.hidden;
  String? _label;
  Future<void>? _initFuture;
  Future<void>? _starting;

  /// The end of the queue [start] and [choose] run through, one at a time.
  Future<void> _tail = Future<void>.value();

  Future<void> _enqueue(Future<void> Function() op) {
    final run = _tail.then((_) => op());
    _tail = run.then((_) {}, onError: (_) {});
    return run;
  }

  String? _vapid;

  /// Set by [disable], cleared when a start registers again: callbacks the
  /// plugin delivers meanwhile (its own unregister's, a late endpoint) are
  /// ignored.
  bool _stopped = false;

  InstantSyncState get state => _state;

  /// The chosen push app's name, while there is one.
  String? get distributorLabel => _label;

  /// The person wants Instant sync (the row's switch).
  bool get enabled => settings.instantSync;

  void _set(InstantSyncState s, {String? label}) {
    if (_state == s && _label == label) return;
    _state = s;
    _label = label;
    notifyListeners();
  }

  /// The server and token of the signed-in session, or null.
  Future<({String server, String token})?> _session() async {
    final server = settings.serverUrl;
    if (settings.mode != DeviceMode.synced || server == null) return null;
    final token = await secrets.session.read();
    return token == null ? null : (server: server, token: token);
  }

  /// Sets the plugin's callbacks once; a failed attempt is tried again.
  Future<void> _init() => _initFuture ??= () async {
    try {
      await port.initialize(
        onNewEndpoint: (e) => unawaited(_onNewEndpoint(e)),
        onRegistrationFailed: () => unawaited(_onFailed()),
        onUnregistered: () => unawaited(_onFailed()),
        onMessage: _onMessage,
      );
    } on Object {
      _initFuture = null;
      rethrow;
    }
  }();

  /// A push arrived. Its content is ignored (decrypted or not): it only means
  /// "something changed, sync". Logs the kind of path only.
  void _onMessage() {
    final run = foreground ? onForegroundPush : onBackgroundPush;
    debugPrint('push: message (${foreground ? 'foreground' : 'background'})');
    if (run == null) return;
    unawaited(
      run().catchError((Object e) {
        debugPrint('push: sync failed: ${_kindOf(e)}');
      }),
    );
  }

  /// Run once the session is known (app start, after a sign-in) and again to
  /// retry after a failure. Calls made while one runs share it.
  Future<void> start() =>
      _starting ??= _enqueue(_start).whenComplete(() => _starting = null);

  /// The app came back to the screen: a start that ended `unavailable` (the
  /// server could not be asked, the plugin failed) is tried again.
  Future<void> retryIfUnavailable() =>
      _state == InstantSyncState.unavailable ? start() : Future<void>.value();

  /// Drops what a device that can't use pushes (any more) may have left.
  Future<void> _clearLeftovers() async {
    if (await secrets.push.read() != null) {
      await disable(unregisterServer: false);
    }
  }

  Future<void> _start() async {
    final session = await _session();
    if (session == null) {
      await _clearLeftovers();
      _set(InstantSyncState.hidden);
      return;
    }
    // The plugin's callbacks first, before any network round trip: a push
    // that arrives while the server is unreachable (or this isolate is still
    // starting) must find a listener, and a start that fails below must not
    // leave the plugin without one.
    if (settings.instantSync) {
      try {
        await _init();
      } on Object catch (e) {
        debugPrint('push: setup failed: ${_kindOf(e)}');
      }
    }
    ServerInfoDto? info;
    try {
      info = await engine.accountInfo(session.server);
    } on Object catch (e) {
      debugPrint('push: server info unavailable: ${_kindOf(e)}');
    }
    if (info != null && !info.push) {
      await _clearLeftovers();
      _set(InstantSyncState.hidden);
      return;
    }
    if (!settings.instantSync) {
      _set(InstantSyncState.off);
      return;
    }
    if (info == null) {
      _set(InstantSyncState.unavailable);
      return;
    }
    _vapid = info.vapidPublicKey;
    // Registered already (a start queued behind a choose): nothing to redo.
    if (_state == InstantSyncState.on) return;
    _stopped = false;
    try {
      await _init();
      if (await port.tryUseCurrentOrDefaultDistributor()) {
        await _register();
        return;
      }
      final all = await port.getDistributors();
      if (all.isEmpty) {
        _set(InstantSyncState.noDistributor);
      } else if (all.length == 1) {
        await port.saveDistributor(all.single);
        await _register();
      } else {
        _set(InstantSyncState.choose);
      }
    } on Object catch (e) {
      debugPrint('push: setup failed: ${_kindOf(e)}');
      _set(InstantSyncState.unavailable);
    }
  }

  Future<void> _register() async {
    _label = await _labelOf(await port.getDistributor());
    await port.register(vapid: _vapid);
  }

  Future<String?> _labelOf(String? package) async {
    if (package == null) return null;
    try {
      return await platform.appLabel(package) ?? package;
    } on Object {
      return package;
    }
  }

  /// The installed push apps, with their names, for the picker.
  Future<List<({String package, String label})>> distributors() async {
    final out = <({String package, String label})>[];
    for (final p in await port.getDistributors()) {
      out.add((package: p, label: await _labelOf(p) ?? p));
    }
    return out;
  }

  Future<void> _onNewEndpoint(PushEndpointData e) async {
    if (_stopped) return;
    final session = await _session();
    if (_stopped || session == null || !settings.instantSync) return;
    // A temporary endpoint is replaced by the real one when it exists.
    if (e.temporary) return;
    final pub = e.pubKey;
    final auth = e.auth;
    if (pub == null || auth == null) {
      _set(InstantSyncState.unavailable);
      return;
    }
    final keys = PushKeys(
      endpoint: e.url,
      p256dh: base64UrlNoPad(pub),
      auth: base64UrlNoPad(auth),
    );
    await secrets.push.write(keys);
    if (_stopped) {
      await secrets.push.delete();
      return;
    }
    await _post(session, keys);
  }

  /// Sends [keys] to the server; one attempt, no retry until the next
  /// [start] or [refreshIfDue].
  Future<bool> _post(
    ({String server, String token}) session,
    PushKeys keys,
  ) async {
    try {
      await engine.pushRegister(
        session.server,
        session.token,
        keys.endpoint,
        keys.p256dh,
        keys.auth,
      );
    } on Object catch (e) {
      debugPrint("push: couldn't register: ${_kindOf(e)}");
      _set(InstantSyncState.unavailable);
      return false;
    }
    if (_stopped) return false;
    settings.lastPushRegister = clock.now().millisecondsSinceEpoch;
    _set(
      InstantSyncState.on,
      label: _label ?? await _labelOf(await _distributor()),
    );
    return true;
  }

  Future<String?> _distributor() async {
    try {
      return await port.getDistributor();
    } on Object {
      return null;
    }
  }

  Future<void> _onFailed() async {
    if (_stopped || !settings.instantSync || await _session() == null) return;
    var none = false;
    try {
      none = (await port.getDistributors()).isEmpty;
    } on Object {
      // Keep it unavailable.
    }
    if (_stopped) return;
    _set(none ? InstantSyncState.noDistributor : InstantSyncState.unavailable);
  }

  /// The row's switch.
  Future<void> setEnabled(bool on) async {
    settings.instantSync = on;
    if (on) {
      await start();
    } else {
      final shown = await _session() != null;
      await disable(unregisterServer: true);
      _set(shown ? InstantSyncState.off : InstantSyncState.hidden);
    }
  }

  /// The person picked [package] in the picker.
  Future<void> choose(String package) => _enqueue(() => _choose(package));

  Future<void> _choose(String package) async {
    _stopped = false;
    try {
      await _init();
      await port.saveDistributor(package);
      await _register();
    } on Object catch (e) {
      debugPrint('push: setup failed: ${_kindOf(e)}');
      _set(InstantSyncState.unavailable);
    }
  }

  /// Stops pushes: the server's registration (best effort, only while a
  /// session exists, when [unregisterServer]), the distributor's and the
  /// stored keys. Leaves the person's preference as it is.
  Future<void> disable({required bool unregisterServer}) async {
    _stopped = true;
    if (unregisterServer) {
      final session = await _session();
      if (session != null) {
        try {
          await engine.pushUnregister(session.server, session.token);
        } on Object catch (e) {
          debugPrint("push: couldn't unregister: ${_kindOf(e)}");
        }
      }
    }
    try {
      await _init();
      await port.unregister();
    } on Object catch (e) {
      debugPrint("push: couldn't unregister the distributor: ${_kindOf(e)}");
    }
    await secrets.push.delete();
    settings.lastPushRegister = null;
    _set(InstantSyncState.hidden);
  }

  /// Sends the stored subscription again when the last registration is older
  /// than [pushRefreshAfter]. Works without [start] (the background worker).
  Future<void> refreshIfDue() async {
    if (!settings.instantSync) return;
    final last = settings.lastPushRegister;
    if (last == null) return;
    final age = clock.now().millisecondsSinceEpoch - last;
    if (age < pushRefreshAfter.inMilliseconds) return;
    final keys = await secrets.push.read();
    final session = await _session();
    if (keys == null || session == null) return;
    await _post(session, keys);
  }
}

/// An error's kind or type, for a log line (never its message).
String _kindOf(Object e) => e is VelvetException ? e.kind : '${e.runtimeType}';
