// The port of apps/web/src/engine/signin.test.ts: the same names, the same
// fixtures. Android stores the account, the server and lastClientId in
// AppSettings (`serverUrl` for the web's `server`), the secrets in
// SecretStore, and sets `mode` after the session.

import 'dart:async';
import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/session_sync.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/state/secret_store.dart';
import 'package:velvet/src/state/settings.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../support/fake_engine.dart';
import '../support/fakes.dart';

const server = 'https://tasks.example.com/sync';
const id = '11111111-1111-4111-8111-111111111111';
const other = '33333333-3333-4333-8333-333333333333';
const email = 'a@example.test';
final key = 'k' * 43;
final newRaw = 'n' * 43;
final wrong = 'w' * 43;
final token = 't' * 43;

VelvetException err(String kind, [String? message, String? code]) =>
    VelvetException(kind, message ?? kind, code: code);

final otherTasks = err(
  'history_mismatch',
  "this server's history doesn't match this device's: this account holds "
      'other tasks',
  'other_tasks',
);

String accountJson(String clientId) =>
    AccountRecord(email: email, clientId: clientId, keyFormat: 2).encode();

String pendingJson(String clientId, String oldClientId, String k) =>
    jsonEncode({'client_id': clientId, 'old_client_id': oldClientId, 'key': k});

/// A failure whose message contains [message] (the web's `toThrow(text)`).
Matcher failsWith(String message) => throwsA(
  isA<VelvetException>().having((e) => e.message, 'message', contains(message)),
);

final fails = throwsA(isA<VelvetException>());

/// The web's fake core: every request is logged in [log], in order, with the
/// rig's settings and secret writes.
class SignInEngine extends FakeEngineApi {
  final List<String> log;

  /// The key that unlocks the account's data.
  final String rightKey;

  /// What the account holds for the right key.
  final KeyFoundDto data;

  SignInEngine(
    this.log, {
    required this.rightKey,
    required this.data,
    String? uid,
  }) {
    signedInResult = SignedInDto(
      token: token,
      uid: uid,
      clientId: id,
      keyFormat: 2,
    );
  }

  @override
  Future<SignedInDto> signup(
    String server,
    String email,
    String password,
    String deviceName,
    String? invite,
  ) {
    log.add('signup');
    return super.signup(server, email, password, deviceName, invite);
  }

  @override
  Future<SignedInDto> login(
    String server,
    String email,
    String password,
    String deviceName,
  ) {
    log.add('login');
    return super.login(server, email, password, deviceName);
  }

  @override
  Future<SignedInDto> redeem(String server, String grant, String deviceName) {
    log.add('redeem');
    return super.redeem(server, grant, deviceName);
  }

  @override
  Future<void> logout(String server, String token) {
    log.add('logout');
    return super.logout(server, token);
  }

  @override
  String newKey() {
    super.newKey();
    return newRaw;
  }

  @override
  String keyWords(String raw) {
    super.keyWords(raw);
    return 'words of ${raw == newRaw ? 'the new key' : 'a key'}';
  }

  @override
  ParsedKeyDto parseKey(String text) {
    super.parseKey(text);
    final t = text.trim();
    if (t.startsWith('words ')) return ParsedKeyDto(key: t.substring(6));
    if (t.length != 43) throw err('invalid_input', 'not a key');
    return ParsedKeyDto(key: t);
  }

  @override
  PairCodeDto parsePairCode(String text) {
    accountCalls.add(FakeCall('parsePairCode', args: {'text': text}));
    return PairCodeDto.pair(server: server, grant: 'g', key: key);
  }

  @override
  Future<ServerProbeDto> probeSession(SessionConfigDto cfg) async {
    final r = await super.probeSession(cfg);
    return data == KeyFoundDto.noData ? ServerProbeDto.noData : r;
  }

  @override
  Future<KeyFoundDto> checkSessionKey(SessionConfigDto cfg) async {
    final which = cfg.key == newRaw
        ? 'new'
        : cfg.key == rightKey
        ? 'right'
        : 'wrong';
    log.add('check $which');
    await super.checkSessionKey(cfg);
    if (data == KeyFoundDto.noData) return KeyFoundDto.noData;
    if (cfg.key == rightKey) return KeyFoundDto.unlocks;
    throw err('wrong_key', "This key doesn't unlock this account's tasks.");
  }

  @override
  Future<SyncResultDto> joinSession(
    SessionConfigDto cfg,
    String? lastClientId,
    JoinModeDto? mode,
  ) {
    log.add('join last=$lastClientId mode=${mode?.name}');
    return super.joinSession(cfg, lastClientId, mode);
  }

  @override
  Future<RejoinDto> rejoin(SessionConfigDto cfg) async {
    log.add('rejoin');
    await super.rejoin(cfg);
    return const RejoinDto(changed: true, applied: 3, leftOut: 0);
  }

  @override
  Future<SyncResultDto> uploadSession(SessionConfigDto cfg) {
    log.add('upload');
    return super.uploadSession(cfg);
  }

  @override
  Future<void> clear() {
    log.add('clear');
    return super.clear();
  }
}

/// Secrets in memory: every write and delete goes to the shared log as
/// `put <name>` / `del <name>`. [hold] can hold a write until it completes.
class LogBackend extends MemorySecretBackend {
  final List<String> out;
  Future<void> Function(String name)? hold;

  LogBackend(this.out, Map<String, String> initial) : super(initial);

  @override
  Future<void> write(String name, String value) async {
    await hold?.call(name);
    out.add('put $name');
    await super.write(name, value);
  }

  @override
  Future<void> delete(String name) async {
    out.add('del $name');
    await super.delete(name);
  }
}

class Rig {
  final List<String> log = [];
  late final SignInEngine engine;
  late final SharedPreferences prefs;
  late final AppSettings settings;
  late final LogBackend backend;
  late final SecretStore secrets;
  late final SignIn signIn;

  /// Every stored setting and secret, by name, sorted.
  List<String> get stored =>
      [...prefs.getKeys(), ...backend.values.keys].toList()..sort();

  int get logouts => log.where((l) => l == 'logout').length;
}

Map<String, Object?> _snapshot(SharedPreferences p) => {
  for (final k in p.getKeys()) k: p.get(k),
};

/// The web's `fakes`: [prefs] and [secrets] are what the device holds.
Future<Rig> fakes({
  Map<String, Object> prefs = const {},
  Map<String, String> secrets = const {},
  bool emailConfirmation = false,
  KeyFoundDto data = KeyFoundDto.unlocks,
  String? rightKey,
  bool ask = false,
  String? pendingUpload,
  bool local = false,
  String? uid,
}) async {
  final r = Rig();
  SharedPreferences.setMockInitialValues(prefs);
  r.prefs = await SharedPreferences.getInstance();
  r.settings = await AppSettings.load();
  // A setting that changes is logged as `put <name>` or `del <name>`.
  var before = _snapshot(r.prefs);
  r.settings.addListener(() {
    final now = _snapshot(r.prefs);
    for (final k in now.keys) {
      if (!before.containsKey(k) || before[k] != now[k]) r.log.add('put $k');
    }
    for (final k in before.keys) {
      if (!now.containsKey(k)) r.log.add('del $k');
    }
    before = now;
  });
  r.backend = LogBackend(r.log, secrets);
  r.secrets = SecretStore(r.backend);
  r.engine = SignInEngine(
    r.log,
    rightKey: rightKey ?? key,
    data: data,
    uid: uid,
  );
  r.engine.serverInfoResult = ServerInfoDto(
    signup: 'open',
    smtp: false,
    emailConfirmation: emailConfirmation,
    version: 't',
    push: false,
  );
  r.engine.joinCheckResult = JoinCheckDto(
    ask: ask,
    sameAccount: false,
    remoteTasks: 1,
    localTasks: 1,
  );
  r.engine.pendingUploadResult = pendingUpload;
  r.engine.hasLocalDataResult = local;
  r.signIn = SignIn(
    engine: r.engine,
    settings: r.settings,
    secrets: r.secrets,
    deviceName: () async => 'Velvet on Pixel 8',
  );
  return r;
}

/// The web's `expect.poll`.
Future<void> until(bool Function() f) async {
  for (var i = 0; i < 1000 && !f(); i++) {
    await Future<void>.delayed(Duration.zero);
  }
  expect(f(), isTrue);
}

const done0 = DoneStep(0);

void main() {
  group('sign-in', () {
    // Rule 1: the session.
    test(
      'wrong credentials say to confirm the address when the server requires it',
      () async {
        final wrongCredentials = err(
          'account',
          'The email address or password is wrong.',
          'wrong_credentials',
        );
        final f = await fakes(emailConfirmation: true);
        f.engine.fail('login', wrongCredentials);
        await expectLater(
          f.signIn.login(server, email, 'pw'),
          failsWith(
            "Couldn't sign in. Check your password, or confirm your email first.",
          ),
        );
        final g = await fakes();
        g.engine.fail('login', wrongCredentials);
        await expectLater(
          g.signIn.login(server, email, 'pw'),
          failsWith('The email address or password is wrong.'),
        );
      },
    );

    test('an unreachable or foreign server says so', () async {
      final f = await fakes();
      f.engine.fail(
        'login',
        err('sync_unreachable', 'sync server unreachable: x'),
      );
      await expectLater(
        f.signIn.login(server, email, 'pw'),
        failsWith("Couldn't reach that address."),
      );
      final g = await fakes();
      g.engine.fail(
        'login',
        err('account', 'the server answered HTTP 404', 'http_404'),
      );
      await expectLater(
        g.signIn.login(server, email, 'pw'),
        failsWith("That address isn't a Velvet server."),
      );
    });

    test('a pairing code signs in with its key', () async {
      final f = await fakes();
      expect(await f.signIn.redeemCode('velvettasks://pair?x'), done0);
      expect(f.log.take(2), ['redeem', 'check right']);
    });

    // Rule 2: the key.
    test(
      'invalid input from parseKey stays on the key step with its message',
      () async {
        final f = await fakes();
        expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
        await expectLater(
          f.signIn.key('not a key'),
          throwsA(
            isA<VelvetException>()
                .having((e) => e.kind, 'kind', 'invalid_input')
                .having((e) => e.message, 'message', 'not a key'),
          ),
        );
        expect(f.log, isNot(contains('logout')));
        expect(await f.signIn.key(key), done0);
      },
    );

    test('a pending key of this account is used', () async {
      final f = await fakes(
        secrets: {PendingKeySecret.name: pendingJson(id, other, key)},
      );
      expect(await f.signIn.login(server, email, 'pw'), done0);
      expect(f.backend.values.containsKey(PendingKeySecret.name), isFalse);
    });

    test(
      'a pending key kept by going local is used by a later sign-in to its account',
      () async {
        // A rotation (other → id) whose commit came back unknown, a sign-out,
        // then "Use on this device only".
        final f = await fakes(
          prefs: {
            'account': accountJson(other),
            'serverUrl': server,
            'lastClientId': other,
          },
          secrets: {
            'encryptionKey': key,
            PendingKeySecret.name: pendingJson(id, other, newRaw),
          },
          rightKey: newRaw,
        );
        await chooseLocalOnly(f.settings, f.secrets);
        expect(f.settings.mode, DeviceMode.local);
        expect(await f.signIn.login(server, email, 'pw'), done0);
        // The pending key, checked against the account.
        expect(f.log, contains('check new'));
        expect(f.backend.values['encryptionKey'], newRaw);
        expect(f.backend.values.containsKey(PendingKeySecret.name), isFalse);
        expect(f.settings.mode, DeviceMode.synced);
      },
    );

    test('a stored key of the same client id is used', () async {
      final f = await fakes(
        prefs: {
          'account': accountJson(id),
          'serverUrl': server,
          'lastClientId': id,
        },
        secrets: {'encryptionKey': key},
      );
      expect(await f.signIn.login(server, email, 'pw'), done0);
    });

    test(
      'a stored key of another client id with the same email and server asks with rotated',
      () async {
        final f = await fakes(
          prefs: {
            'account': accountJson(other),
            'serverUrl': server,
            'lastClientId': other,
          },
          secrets: {'encryptionKey': wrong},
        );
        expect(await f.signIn.login(server, email, 'pw'), const KeyStep(true));
      },
    );

    // Rule 3: a new key.
    test('an empty account gets a new key and the words step', () async {
      final f = await fakes(data: KeyFoundDto.noData);
      expect(
        await f.signIn.login(server, email, 'pw'),
        const WordsStep('words of the new key'),
      );
      expect(f.stored, isEmpty);
      expect(await f.signIn.continueWith(SignInChoice.wordsSaved), done0);
      expect(f.backend.values['encryptionKey'], newRaw);
    });

    test(
      'signup with confirmation stores everything but lastClientId',
      () async {
        final f = await fakes(emailConfirmation: true);
        expect(
          await f.signIn.signup(server, email, 'pw', null),
          const WordsStep('words of the new key'),
        );
        expect(
          await f.signIn.continueWith(SignInChoice.wordsSaved),
          const UnconfirmedStep(),
        );
        expect(f.stored, [
          'account',
          'encryptionKey',
          'lastEmail',
          'mode',
          'serverUrl',
          'session',
        ]);
        // The session is the last secret; the mode follows it.
        final puts = f.log.where((l) => l.startsWith('put ')).toList();
        expect(puts.sublist(puts.length - 2), ['put session', 'put mode']);
        expect(f.settings.mode, DeviceMode.synced);
        expect(f.log, isNot(contains('logout')));
      },
    );

    // Rule 4: the key check.
    test('a new key meeting data fails and revokes the session', () async {
      final f = await fakes(rightKey: key);
      await f.signIn.signup(server, email, 'pw', null);
      await expectLater(
        f.signIn.continueWith(SignInChoice.wordsSaved),
        failsWith(
          'This account already has tasks: enter its 24 words or its key.',
        ),
      );
      expect(f.log, contains('logout'));
      expect(f.stored, isEmpty);
    });

    test('wrong key keeps the session for another try', () async {
      final f = await fakes();
      expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
      await expectLater(
        f.signIn.key(wrong),
        throwsA(
          isA<VelvetException>()
              .having((e) => e.kind, 'kind', 'wrong_key')
              .having(
                (e) => e.message,
                'message',
                "This key doesn't unlock this account's tasks.",
              ),
        ),
      );
      expect(f.log, isNot(contains('logout')));
      expect(f.stored, isEmpty);
      expect(await f.signIn.key(key), done0);
    });

    // Rule 5: an unfinished upload elsewhere.
    test(
      "an unfinished upload to another server asks to keep the server's tasks",
      () async {
        const old = 'https://old.example.com/sync';
        final f = await fakes(pendingUpload: old);
        await f.signIn.login(server, email, 'pw');
        expect(await f.signIn.key(key), const UploadPendingStep(old));
        await expectLater(
          f.signIn.continueWith(SignInChoice.join(JoinModeDto.merge)),
          fails,
        );
        expect(
          await f.signIn.continueWith(
            SignInChoice.join(JoinModeDto.keepRemote),
          ),
          done0,
        );
        expect(f.log, contains('join last=null mode=keepRemote'));
      },
    );

    // Rule 6: the mode.
    test('the same account puts back what the server lost, without a '
        'question', () async {
      final f = await fakes(
        prefs: {
          'account': accountJson(id),
          'serverUrl': server,
          'lastClientId': id,
        },
        secrets: {'encryptionKey': key},
        data: KeyFoundDto.noData,
      );
      f.engine.syncResult = const SyncResultDto(
        changed: false,
        putBack: 2,
        leftOut: 1,
      );
      expect(
        await f.signIn.login(server, email, 'pw'),
        const DoneStep(0, 1, 2),
      );
      expect(f.log, isNot(contains('upload')));
    });

    test("a restored account is put back under this device's key", () async {
      for (final known in [true, false]) {
        final f = await fakes(
          prefs: {
            'account': accountJson(other),
            'serverUrl': server,
            'lastClientId': other,
            'serverRestored': true,
          },
          secrets: {'encryptionKey': key},
        );
        if (known) f.engine.known = {id, other};
        expect(await f.signIn.login(server, email, 'pw'), isA<DoneStep>());
        final putBack = f.engine.calls.where((c) => c.startsWith('putBack'));
        // Otherwise another device did it, and the key is the same.
        expect(putBack, hasLength(known ? 1 : 0));
        expect(f.log.contains('rejoin'), isTrue);
        expect(f.settings.lastClientId, known ? 'put-back' : id);
        expect(f.settings.serverRestored, isNull);
        expect(f.backend.values['encryptionKey'], key);
      }
    });

    test('a rotated account rejoins', () async {
      final f = await fakes(
        prefs: {
          'account': accountJson(other),
          'serverUrl': server,
          'lastClientId': other,
        },
        secrets: {'encryptionKey': wrong},
      );
      await f.signIn.login(server, email, 'pw');
      expect(await f.signIn.key('words $key'), const DoneStep(3));
      expect(f.log, contains('rejoin'));
      expect(
        f.settings.account,
        const AccountRecord(email: email, clientId: id, keyFormat: 2),
      );
      expect(f.settings.lastClientId, id);
    });

    test(
      'a device that synced here before is asked with rejoin recommended',
      () async {
        final f = await fakes(
          prefs: {'serverUrl': server, 'lastClientId': other, 'mode': 'local'},
        );
        await f.signIn.login(server, email, 'pw');
        expect(
          await f.signIn.key(key),
          const QuestionStep(recommendRejoin: true, rejoin: true),
        );
        expect(
          await f.signIn.continueWith(SignInChoice.join(JoinModeDto.merge)),
          done0,
        );
        expect(f.log, contains('join last=$other mode=merge'));
      },
    );

    test(
      'a device that never synced is asked when the core says so, without rejoin',
      () async {
        final f = await fakes(ask: true);
        await f.signIn.login(server, email, 'pw');
        expect(
          await f.signIn.key(key),
          const QuestionStep(recommendRejoin: false, rejoin: false),
        );
        await expectLater(
          f.signIn.continueWith(SignInChoice.join(JoinModeDto.rejoin)),
          fails,
        );
        expect(
          await f.signIn.continueWith(SignInChoice.join(JoinModeDto.merge)),
          done0,
        );
      },
    );

    test(
      'a device that synced another server is asked with rejoin offered, not recommended',
      () async {
        final f = await fakes(
          prefs: {
            'serverUrl': 'https://elsewhere.example/sync',
            'lastClientId': other,
            'mode': 'local',
          },
          ask: true,
        );
        await f.signIn.login(server, email, 'pw');
        expect(
          await f.signIn.key(key),
          const QuestionStep(recommendRejoin: false, rejoin: true),
        );
      },
    );

    // Rule 7: join errors.
    test('a refused rejoin asks again without rejoin', () async {
      final f = await fakes(
        prefs: {'serverUrl': server, 'lastClientId': other},
      );
      f.engine.fail('rejoin', otherTasks);
      await f.signIn.login(server, email, 'pw');
      await f.signIn.key(key);
      expect(
        await f.signIn.continueWith(SignInChoice.join(JoinModeDto.rejoin)),
        const QuestionStep(recommendRejoin: false, rejoin: false),
      );
      await expectLater(
        f.signIn.continueWith(SignInChoice.join(JoinModeDto.rejoin)),
        fails,
      );
      expect(
        await f.signIn.continueWith(SignInChoice.join(JoinModeDto.keepLocal)),
        done0,
      );
    });

    test('a refused rejoin onto no tasks asks to upload', () async {
      final f = await fakes(
        prefs: {
          'account': accountJson(other),
          'serverUrl': server,
          'lastClientId': other,
        },
        secrets: {'encryptionKey': wrong},
      );
      f.engine.fail('rejoin', err('invalid_input', 'no tasks', 'no_tasks'));
      await f.signIn.login(server, email, 'pw');
      expect(await f.signIn.key(key), const UploadStep());
    });

    test(
      'a join that needs a mode asks (rejoin only for a device that synced before)',
      () async {
        final f = await fakes();
        f.engine.fail('joinSession', err('invalid_input', 'x', 'choose_join'));
        await f.signIn.login(server, email, 'pw');
        expect(
          await f.signIn.key(key),
          const QuestionStep(recommendRejoin: false, rejoin: false),
        );
      },
    );

    test('a join to an account without tasks asks to upload', () async {
      final f = await fakes();
      f.engine.fail('joinSession', err('unknown_account'));
      await f.signIn.login(server, email, 'pw');
      expect(await f.signIn.key(key), const UploadStep());
    });

    test('a history mismatch asks with rejoin recommended', () async {
      final f = await fakes();
      f.engine.fail(
        'joinSession',
        err(
          'history_mismatch',
          "this server's history doesn't match this device's: gone",
        ),
      );
      await f.signIn.login(server, email, 'pw');
      expect(
        await f.signIn.key(key),
        const QuestionStep(recommendRejoin: true, rejoin: true),
      );
    });

    // Rule 8: success and failure.
    test('success stores the session last', () async {
      final f = await fakes(
        prefs: {'serverUrl': server, 'lastClientId': id},
        secrets: {PendingKeySecret.name: pendingJson(other, id, newRaw)},
      );
      // When the session is written, everything else is in place; the mode is
      // set after it.
      Map<String, Object?>? atSession;
      f.backend.hold = (name) async {
        if (name != 'session') return;
        atSession = {
          'encryptionKey': f.backend.values['encryptionKey'],
          'account': f.settings.account,
          'lastClientId': f.settings.lastClientId,
          'serverUrl': f.settings.serverUrl,
          'mode': f.prefs.getString('mode'),
        };
      };
      // A pending key of another client id that isn't this account's (none
      // was stored) stays.
      expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
      expect(await f.signIn.key(key), done0);
      expect(atSession, {
        'encryptionKey': key,
        'account': const AccountRecord(
          email: email,
          clientId: id,
          keyFormat: 2,
        ),
        'lastClientId': id,
        'serverUrl': server,
        'mode': null,
      });
      // lastClientId and serverUrl already held these values: only the
      // changes are logged.
      final puts = f.log.where((l) => l.startsWith('put ')).toList();
      expect(puts, [
        'put encryptionKey',
        'put account',
        'put lastEmail',
        'put session',
        'put mode',
      ]);
      expect(f.backend.values.containsKey(PendingKeySecret.name), isTrue);
    });

    test(
      'success stores in order, the session last and then the mode',
      () async {
        final f = await fakes();
        await f.signIn.login(server, email, 'pw');
        expect(await f.signIn.key(key), done0);
        final puts = f.log.where((l) => l.startsWith('put ')).toList();
        expect(puts, [
          'put encryptionKey',
          'put account',
          'put lastClientId',
          'put lastEmail',
          'put serverUrl',
          'put session',
          'put mode',
        ]);
        expect(f.prefs.getString('mode'), 'synced');
      },
    );

    test(
      'a dropped pending key of this account is deleted on success',
      () async {
        final f = await fakes(
          prefs: {
            'account': accountJson(id),
            'serverUrl': server,
            'lastClientId': id,
          },
          secrets: {
            'encryptionKey': key,
            PendingKeySecret.name: pendingJson(
              other,
              '44444444-4444-4444-8444-444444444444',
              newRaw,
            ),
          },
        );
        await f.signIn.login(server, email, 'pw');
        expect(f.backend.values.containsKey(PendingKeySecret.name), isFalse);
      },
    );

    test('a failure stores nothing and revokes the session', () async {
      final f = await fakes(prefs: {'mode': 'local'});
      f.engine.fail('joinSession', err('storage', 'storage error: disk full'));
      await f.signIn.login(server, email, 'pw');
      await expectLater(
        f.signIn.key(key),
        failsWith('storage error: disk full'),
      );
      expect(f.log, contains('logout'));
      expect(f.stored, ['mode']);
      // The sign-in is over: there is nothing to continue.
      await expectLater(f.signIn.key(key), fails);
    });

    test('cancel revokes the session', () async {
      final f = await fakes();
      await f.signIn.login(server, email, 'pw');
      await f.signIn.cancel();
      expect(f.log, ['login', 'logout']);
      expect(f.stored, isEmpty);
    });

    test('cancel during a join stores nothing', () async {
      final finish = Completer<SyncResultDto>();
      final f = await fakes();
      f.engine.answer('joinSession', (_) => finish.future);
      await f.signIn.login(server, email, 'pw');
      final step = f.signIn.key(key);
      await until(() => f.log.any((l) => l.startsWith('join ')));
      await f.signIn.cancel();
      finish.complete(
        const SyncResultDto(changed: false, putBack: 0, leftOut: 0),
      );
      await expectLater(step, failsWith('the sign-in was cancelled'));
      expect(f.stored, isEmpty);
      expect(f.logouts, 1);
    });

    test('a cancel while the session is being made ends the sign-in', () async {
      final finish = Completer<SignedInDto>();
      final f = await fakes();
      f.engine.answer('login', (_) => finish.future);
      final step = f.signIn.login(server, email, 'pw');
      await until(() => f.engine.callsTo('login').isNotEmpty);
      await f.signIn.cancel();
      finish.complete(SignedInDto(token: token, clientId: id, keyFormat: 2));
      await expectLater(step, failsWith('the sign-in was cancelled'));
      // The web's fake login isn't logged; this one is.
      expect(f.log, ['login', 'logout']);
      expect(f.stored, isEmpty);
    });

    test(
      'a cancel while a new sign-in revokes the one before ends the new one',
      () async {
        final release = Completer<void>();
        final f = await fakes();
        expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
        f.engine.answer('logout', (_) => release.future);
        // Revokes the first sign-in's session: held.
        final step = f.signIn.login(server, email, 'pw');
        await until(() => f.engine.callsTo('logout').isNotEmpty);
        await f.signIn.cancel();
        release.complete();
        await expectLater(step, failsWith('the sign-in was cancelled'));
        expect(f.stored, isEmpty);
      },
    );

    test(
      'a cancel while the sign-in is being stored stores no session',
      () async {
        // The device's own account: the stored key, a sync (no question),
        // then the store. Android reads the server setting synchronously, so
        // the web's held read becomes a held write of the key, the first
        // thing the store writes.
        final finish = Completer<void>();
        var held = false;
        final f = await fakes(
          prefs: {
            'account': accountJson(id),
            'serverUrl': server,
            'lastClientId': id,
          },
          secrets: {'encryptionKey': key},
        );
        f.backend.hold = (name) {
          if (name != 'encryptionKey') return Future.value();
          held = true;
          return finish.future;
        };
        final step = f.signIn.login(server, email, 'pw');
        await until(() => held);
        await f.signIn.cancel();
        finish.complete();
        await expectLater(step, failsWith('the sign-in was cancelled'));
        expect(f.backend.values.containsKey('session'), isFalse);
        expect(f.logouts, 1);
      },
    );

    test(
      'an unconfirmed or disabled account says so before the key step',
      () async {
        final f = await fakes();
        f.engine.answer('probeSession', ServerProbeDto.refused);
        f.engine.fail('me', err('account', 'disabled', 'account_disabled'));
        await expectLater(
          f.signIn.login(server, email, 'pw'),
          failsWith("This account is disabled. Ask the server's operator."),
        );
        expect(f.log, contains('logout'));
        final g = await fakes();
        g.engine.answer('probeSession', ServerProbeDto.refused);
        g.engine.fail(
          'me',
          err(
            'email_unconfirmed',
            'Confirm your email to start syncing. Your tasks are safe on '
                'this device.',
          ),
        );
        await expectLater(
          g.signIn.login(server, email, 'pw'),
          failsWith('Confirm your email to start syncing.'),
        );
        // Refused for another reason: the key step asks.
        final h = await fakes();
        h.engine.answer('probeSession', ServerProbeDto.refused);
        expect(await h.signIn.login(server, email, 'pw'), const KeyStep(false));
      },
    );

    test('a new sign-in revokes the one before', () async {
      final f = await fakes();
      await f.signIn.login(server, email, 'pw');
      await f.signIn.login(server, email, 'pw');
      expect(f.log, ['login', 'logout', 'login']);
    });

    // Android's own.
    test(
      'a cancel while the key is stored leaves no session of the account before',
      () async {
        // A device signed in to another account (its session still stored)
        // signs in to this one; the cancel lands while the new key is
        // written. The old session must not stay next to the new account.
        final finish = Completer<void>();
        var held = false;
        final f = await fakes(
          prefs: {
            'account': accountJson(other),
            'serverUrl': server,
            'lastClientId': other,
          },
          secrets: {'session': 'old-session', 'encryptionKey': wrong},
        );
        expect(await f.signIn.login(server, email, 'pw'), const KeyStep(true));
        f.backend.hold = (name) {
          if (name != 'encryptionKey') return Future.value();
          held = true;
          return finish.future;
        };
        final step = f.signIn.key(key);
        await until(() => held);
        await f.signIn.cancel();
        finish.complete();
        await expectLater(step, failsWith('the sign-in was cancelled'));
        expect(f.backend.values.containsKey('session'), isFalse);
        expect(f.logouts, 1);
      },
    );

    // The brief's "a sign-in that never finishes stores nothing": a sign-in
    // that stops at the words step (no cancel) has stored nothing.
    test('a sign-in left at the words step stores nothing', () async {
      final f = await fakes(prefs: {'mode': 'local'});
      expect(
        await f.signIn.signup(server, email, 'pw', null),
        const WordsStep('words of the new key'),
      );
      expect(f.stored, ['mode']);
      expect(f.prefs.getString('mode'), 'local');
      expect(f.log.where((l) => l.startsWith('put ')), isEmpty);
    });

    test('sign-in with the server down stores nothing', () async {
      final f = await fakes();
      f.engine.fail(
        'login',
        err('sync_unreachable', 'sync server unreachable: x'),
      );
      await expectLater(
        f.signIn.login(server, email, 'pw'),
        throwsA(
          isA<VelvetException>()
              .having((e) => e.kind, 'kind', 'sync_unreachable')
              .having(
                (e) => e.message,
                'message',
                "Couldn't reach that address.",
              ),
        ),
      );
      expect(f.stored, isEmpty);
      expect(f.log, ['login']);
      expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
    });

    test('a non-Velvet address says so', () async {
      final f = await fakes();
      f.engine.fail(
        'login',
        err('account', 'the server answered HTTP 404', 'http_404'),
      );
      await expectLater(
        f.signIn.login(server, email, 'pw'),
        throwsA(
          isA<VelvetException>()
              .having((e) => e.kind, 'kind', 'account')
              .having((e) => e.code, 'code', 'http_404')
              .having(
                (e) => e.message,
                'message',
                "That address isn't a Velvet server.",
              ),
        ),
      );
      expect(f.stored, isEmpty);
    });
  });

  // The cross-account question (the CLI's asks_about_other_account).
  group('other account', () {
    const uidA = 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa';
    const uidB = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';
    Map<String, Object> synced([Map<String, Object> over = const {}]) => {
      'lastUid': uidA,
      'lastEmail': 'first@example.test',
      'lastClientId': other,
      ...over,
    };
    const asked = OtherAccountStep(other: 'first@example.test', email: email);

    test('asks_when_local_tasks_last_synced_another_account', () async {
      final f = await fakes(prefs: synced(), local: true, uid: uidB);
      expect(await f.signIn.login(server, email, 'pw'), asked);
      // Nothing was probed, checked, uploaded or cleared, and nothing is stored.
      expect(f.log, ['login']);
      expect(f.settings.lastUid, uidA);
    });

    test('says another account when no email is stored', () async {
      final f = await fakes(prefs: {'lastUid': uidA}, local: true, uid: uidB);
      expect(
        await f.signIn.login(server, email, 'pw'),
        const OtherAccountStep(other: null, email: email),
      );
    });

    test('add_local_continues_the_usual_path', () async {
      final f = await fakes(prefs: synced(), local: true, uid: uidB, ask: true);
      await f.signIn.login(server, email, 'pw');
      expect(
        await f.signIn.continueWith(SignInChoice.addLocal),
        const KeyStep(false),
      );
      expect(
        await f.signIn.key(key),
        const QuestionStep(recommendRejoin: false, rejoin: true),
      );
      expect(f.log, isNot(contains('clear')));
    });

    test('add_local to another account on the same server does not recommend '
        'rejoin', () async {
      final f = await fakes(
        prefs: synced({'serverUrl': server}),
        local: true,
        uid: uidB,
        ask: true,
      );
      await f.signIn.login(server, email, 'pw');
      await f.signIn.continueWith(SignInChoice.addLocal);
      expect(
        await f.signIn.key(key),
        const QuestionStep(recommendRejoin: false, rejoin: true),
      );
    });

    test('remove_local_clears_before_joining', () async {
      final f = await fakes(prefs: synced(), local: true, uid: uidB);
      await f.signIn.login(server, email, 'pw');
      expect(
        await f.signIn.continueWith(SignInChoice.removeLocal),
        const KeyStep(false),
      );
      expect(f.log, isNot(contains('clear'))); // not before the key is verified
      expect(await f.signIn.key(key), done0);
      expect(f.log.indexOf('clear'), greaterThan(f.log.indexOf('check right')));
      expect(
        f.log.indexOf('clear'),
        lessThan(f.log.indexWhere((l) => l.startsWith('join'))),
      );
      expect(f.log, contains('join last=null mode=null'));
      expect(f.settings.lastUid, uidB);
      expect(f.settings.lastEmail, email);
    });

    test(
      'remove_local does not clear while an upload to another server is pending',
      () async {
        const elsewhere = 'https://elsewhere.example.com/sync';
        final f = await fakes(
          prefs: synced(),
          local: true,
          uid: uidB,
          pendingUpload: elsewhere,
        );
        await f.signIn.login(server, email, 'pw');
        await f.signIn.continueWith(SignInChoice.removeLocal);
        expect(await f.signIn.key(key), const UploadPendingStep(elsewhere));
        expect(f.log, isNot(contains('clear')));
      },
    );

    test('cancel_stores_nothing', () async {
      final f = await fakes(prefs: synced(), local: true, uid: uidB);
      await f.signIn.login(server, email, 'pw');
      await f.signIn.cancel();
      expect(f.log, contains('logout'));
      expect(f.log, isNot(contains('clear')));
      expect(f.stored, ['lastClientId', 'lastEmail', 'lastUid']);
    });

    test('no_question_after_a_key_replacement', () async {
      // Same account (uid), new client id.
      final f = await fakes(
        prefs: synced({'lastUid': uidA}),
        local: true,
        uid: uidA,
      );
      expect(
        await f.signIn.login(server, email, 'pw'),
        isNot(isA<OtherAccountStep>()),
      );
    });

    test('no_question_for_a_never_synced_device', () async {
      final f = await fakes(local: true, uid: uidB);
      expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
    });

    test('no_question_without_local_data', () async {
      final f = await fakes(prefs: synced(), uid: uidB);
      expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
    });

    test('missing_uid_falls_back_to_last_client_id', () async {
      // A 0.5 server sends no uid: a different last client id asks, the same
      // one does not.
      final asks = await fakes(prefs: {'lastClientId': other}, local: true);
      expect(
        await asks.signIn.login(server, email, 'pw'),
        isA<OtherAccountStep>(),
      );
      final same = await fakes(prefs: {'lastClientId': id}, local: true);
      expect(
        await same.signIn.login(server, email, 'pw'),
        isNot(isA<OtherAccountStep>()),
      );
      // A stored uid with no uid from the server falls back the same way.
      final half = await fakes(
        prefs: {'lastUid': uidA, 'lastClientId': other},
        local: true,
      );
      expect(
        await half.signIn.login(server, email, 'pw'),
        isA<OtherAccountStep>(),
      );
    });

    test('missing_uid_same_email_and_server_does_not_ask', () async {
      // A key replacement elsewhere changed the client id; the same email on
      // the same server is the same account.
      Future<SignInStep> loginWith(
        Map<String, Object> prefs, {
        String? uid,
      }) async {
        final f = await fakes(prefs: prefs, local: true, uid: uid);
        return f.signIn.login(server, email, 'pw');
      }

      expect(
        await loginWith({
          'lastClientId': other,
          'lastEmail': email.toUpperCase(),
          'serverUrl': server,
        }),
        isNot(isA<OtherAccountStep>()),
      );
      expect(
        await loginWith({
          'lastUid': uidA,
          'lastClientId': other,
          'lastEmail': email,
          'serverUrl': server,
        }),
        isNot(isA<OtherAccountStep>()),
      );
      // Another email, or another server, still asks.
      expect(
        await loginWith({
          'lastClientId': other,
          'lastEmail': 'first@example.test',
          'serverUrl': server,
        }),
        isA<OtherAccountStep>(),
      );
      expect(
        await loginWith({
          'lastClientId': other,
          'lastEmail': email,
          'serverUrl': 'https://elsewhere.example/sync',
        }),
        isA<OtherAccountStep>(),
      );
      // Uids known on both sides still decide.
      expect(
        await loginWith({
          'lastUid': uidA,
          'lastClientId': other,
          'lastEmail': email,
          'serverUrl': server,
        }, uid: uidB),
        isA<OtherAccountStep>(),
      );
    });

    test("a pairing code's key survives the question", () async {
      final f = await fakes(prefs: synced(), local: true, uid: uidB, ask: true);
      expect(
        await f.signIn.redeemCode('velvettasks://pair?x'),
        isA<OtherAccountStep>(),
      );
      expect(
        await f.signIn.continueWith(SignInChoice.addLocal),
        const QuestionStep(recommendRejoin: false, rejoin: true),
      );
    });

    test(
      'a pairing code takes the uid from me when the session has none',
      () async {
        final f = await fakes(prefs: synced(), local: true);
        f.engine.meResult = const MeDto(
          email: email,
          emailVerified: true,
          uid: uidB,
          clientId: id,
          keyFormat: 2,
        );
        expect(await f.signIn.redeemCode('velvettasks://pair?x'), asked);
      },
    );

    test(
      'stores lastUid and lastEmail only when the sign-in completes',
      () async {
        final f = await fakes(uid: uidB);
        await f.signIn.login(server, email, 'pw');
        expect(f.stored, isEmpty);
        await f.signIn.key(key);
        expect(f.settings.lastUid, uidB);
        expect(f.settings.lastEmail, email);
      },
    );
  });

  group('changesAdded', () {
    test('counts', () {
      expect(
        changesAdded(1),
        '1 change from this device was added after the key change.',
      );
      expect(
        changesAdded(3),
        '3 changes from this device were added after the key change.',
      );
    });
    test('says what was left out', () {
      expect(changesReport(0, 0), isNull);
      expect(
        changesReport(0, 1),
        "1 change from this device wasn't added: the account has a newer "
        'version, or deleted it.',
      );
      expect(
        changesReport(1, 2),
        '1 change from this device was added after the key change. '
        "2 changes from this device weren't added: the account has newer "
        'versions, or deleted them.',
      );
    });
    test('says what the server got back', () {
      expect(
        changesReport(0, 0, 1),
        'The server was missing 1 change. This device put it back.',
      );
      expect(
        changesReport(0, 0, 3),
        'The server was missing 3 changes. This device put them back.',
      );
    });
  });
}
