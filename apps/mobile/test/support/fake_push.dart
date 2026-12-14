import 'package:velvet/src/push/push_service.dart';
import 'package:velvet/src/push/unified_push_port.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';

import 'fake_engine.dart';
import 'fakes.dart';

/// A [UnifiedPushPort] with scripted distributors. Tests call
/// [deliverEndpoint] and friends for what the plugin would call back.
class FakeUnifiedPush implements UnifiedPushPort {
  FakeUnifiedPush({this.installed = const [], this.defaultPackage});

  List<String> installed;

  /// The saved or system-default distributor.
  String? defaultPackage;
  final List<String> calls = [];
  String? lastVapid;

  /// Makes the next [initialize] throw.
  bool failInitializeOnce = false;

  /// Makes the next this many [initialize] calls throw.
  int failInitializeTimes = 0;
  void Function(PushEndpointData)? _onEndpoint;
  void Function()? _onFailed;
  void Function()? _onUnregistered;
  void Function()? _onMessage;

  /// What [register] delivers by itself; null: nothing until a test does.
  PushEndpointData? autoEndpoint;

  @override
  Future<bool> initialize({
    required void Function(PushEndpointData endpoint) onNewEndpoint,
    required void Function() onRegistrationFailed,
    required void Function() onUnregistered,
    void Function()? onMessage,
  }) async {
    calls.add('initialize');
    if (failInitializeTimes > 0) {
      failInitializeTimes--;
      throw StateError('plugin not ready');
    }
    if (failInitializeOnce) {
      failInitializeOnce = false;
      throw StateError('plugin not ready');
    }
    _onEndpoint = onNewEndpoint;
    _onFailed = onRegistrationFailed;
    _onUnregistered = onUnregistered;
    _onMessage = onMessage;
    return defaultPackage != null;
  }

  @override
  Future<bool> tryUseCurrentOrDefaultDistributor() async {
    calls.add('tryUseCurrentOrDefaultDistributor');
    return defaultPackage != null;
  }

  @override
  Future<List<String>> getDistributors() async => installed;

  @override
  Future<String?> getDistributor() async => defaultPackage;

  @override
  Future<void> saveDistributor(String package) async {
    calls.add('saveDistributor:$package');
    defaultPackage = package;
  }

  @override
  Future<void> register({String? vapid}) async {
    calls.add('register');
    lastVapid = vapid;
    final e = autoEndpoint;
    if (e != null) _onEndpoint!(e);
  }

  @override
  Future<void> unregister() async => calls.add('unregister');

  void deliverEndpoint(PushEndpointData e) => _onEndpoint!(e);
  void deliverFailure() => _onFailed!();
  void deliverUnregistered() => _onUnregistered!();

  /// A push arrives (the plugin's `onMessage`); a no-op without a handler.
  void deliverMessage() => _onMessage?.call();
}

/// A [PushService] whose state a test sets; it talks to nothing.
class FakePushService extends PushService {
  FakePushService(
    AppSettings settings, {
    this.fakeState = InstantSyncState.on,
    this.label,
    this.apps = const [],
  }) : super(
         engine: FakeEngineApi(),
         settings: settings,
         secrets: SecretStore(MemorySecretBackend()),
         platform: FakePlatformInfo(),
         port: FakeUnifiedPush(),
       );

  InstantSyncState fakeState;
  String? label;
  List<({String package, String label})> apps;
  bool wanted = true;
  final List<String> chosen = [];

  void update(InstantSyncState s, {String? label}) {
    fakeState = s;
    this.label = label;
    notifyListeners();
  }

  @override
  InstantSyncState get state => fakeState;

  @override
  String? get distributorLabel => label;

  @override
  bool get enabled => wanted;

  @override
  Future<void> setEnabled(bool on) async {
    wanted = on;
    update(on ? InstantSyncState.on : InstantSyncState.off, label: label);
  }

  @override
  Future<void> choose(String package) async => chosen.add(package);

  @override
  Future<List<({String package, String label})>> distributors() async => apps;
}
