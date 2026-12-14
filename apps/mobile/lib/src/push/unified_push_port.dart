import 'package:flutter/foundation.dart' show debugPrint;
import 'package:unifiedpush/unifiedpush.dart';

/// A push subscription the distributor handed over. [pubKey] and [auth] are
/// null when the distributor sent no keys. Never log it.
class PushEndpointData {
  final String url;
  final String? pubKey;
  final String? auth;

  /// The distributor has no permanent endpoint yet.
  final bool temporary;

  const PushEndpointData(
    this.url, {
    this.pubKey,
    this.auth,
    this.temporary = false,
  });

  @override
  String toString() => 'PushEndpointData(<redacted>)';
}

/// The `unifiedpush` plugin's static API, so tests can fake it. Callbacks are
/// set by [initialize] (the plugin keeps one set per isolate).
abstract class UnifiedPushPort {
  /// Sets the callbacks. True when a distributor is already saved.
  /// [onMessage] is told a push arrived; its content is never passed on (a
  /// push only means "sync now").
  Future<bool> initialize({
    required void Function(PushEndpointData endpoint) onNewEndpoint,
    required void Function() onRegistrationFailed,
    required void Function() onUnregistered,
    void Function()? onMessage,
  });

  /// Uses the saved distributor or the system's default one; false when
  /// neither exists.
  Future<bool> tryUseCurrentOrDefaultDistributor();

  /// The packages of the installed distributors.
  Future<List<String>> getDistributors();

  /// The saved distributor's package, if any.
  Future<String?> getDistributor();

  Future<void> saveDistributor(String package);

  /// Asks the saved distributor for an endpoint, which arrives as
  /// `onNewEndpoint`. [vapid] is the server's VAPID public key.
  Future<void> register({String? vapid});

  Future<void> unregister();
}

/// The real plugin.
class PluginUnifiedPush implements UnifiedPushPort {
  const PluginUnifiedPush();

  @override
  Future<bool> initialize({
    required void Function(PushEndpointData endpoint) onNewEndpoint,
    required void Function() onRegistrationFailed,
    required void Function() onUnregistered,
    void Function()? onMessage,
  }) => UnifiedPush.initialize(
    onNewEndpoint: (e, _) => onNewEndpoint(
      PushEndpointData(
        e.url,
        pubKey: e.pubKeySet?.pubKey,
        auth: e.pubKeySet?.auth,
        temporary: e.temporary,
      ),
    ),
    onRegistrationFailed: (_, _) => onRegistrationFailed(),
    onUnregistered: (_) => onUnregistered(),
    onMessage: onMessage == null
        ? null
        : (m, _) {
            // Only whether the distributor's keys decrypted it, never what
            // it holds.
            debugPrint('push: ${m.decrypted ? 'decrypted' : 'not decrypted'}');
            onMessage();
          },
  );

  @override
  Future<bool> tryUseCurrentOrDefaultDistributor() =>
      UnifiedPush.tryUseCurrentOrDefaultDistributor();

  @override
  Future<List<String>> getDistributors() => UnifiedPush.getDistributors();

  @override
  Future<String?> getDistributor() => UnifiedPush.getDistributor();

  @override
  Future<void> saveDistributor(String package) =>
      UnifiedPush.saveDistributor(package);

  @override
  Future<void> register({String? vapid}) => UnifiedPush.register(vapid: vapid);

  @override
  Future<void> unregister() => UnifiedPush.unregister();
}
