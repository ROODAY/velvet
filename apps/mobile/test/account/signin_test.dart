// The port of apps/web/src/engine/signin.test.ts: the same names, the same
// fixtures. Android stores the account, the server and lastClientId in
// AppSettings (`serverUrl` for the web's `server`), the secrets in SecretStore
// (`prioKey` for the web's `syncKey`), and sets `mode` after the session.

import 'dart:async';
import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/account/session_sync.dart';
import 'package:prio/src/account/signin.dart';
import 'package:prio/src/core/engine.dart';
import 'package:prio/src/rust/api/types.dart';
import 'package:prio/src/state/secret_store.dart';
import 'package:prio/src/state/settings.dart';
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

PrioException err(String kind, [String? message, String? code]) =>
    PrioException(kind, message ?? kind, code: code);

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
  isA<PrioException>().having((e) => e.message, 'message', contains(message)),
);

final fails = throwsA(isA<PrioException>());

/// The web's fake core: every request is logged in [log], in order, with the
/// rig's settings and secret writes.
class SignInEngine extends FakeEngineApi {
  final List<String> log;

  /// The key that unlocks the account's data.
  final String rightKey;

  /// What the account holds for the right key.
  final KeyFoundDto data;

  SignInEngine(this.log, {required this.rightKey, required this.data}) {
    signedInResult = SignedInDto(token: token, clientId: id, keyFormat: 2);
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
    if (t.startsWith('prio1:')) {
      final parts = t.split(':');
      return ParsedKeyDto(key: parts[2], legacyClientId: parts[1]);
    }
    if (t.startsWith('words ')) return ParsedKeyDto(key: t.substring(6));
    if (t.length != 43) throw err('invalid_input', 'invalid input: not a key');
    return ParsedKeyDto(key: t);
  }

  @override
  PairCodeDto parsePairCode(String text) {
    accountCalls.add(FakeCall('parsePairCode', args: {'text': text}));
    if (text.startsWith('prio://join')) {
      return PairCodeDto.join(server: server, key: key, clientId: id);
    }
    return PairCodeDto.pair(server: server, grant: 'g', key: key);
  }

  @override
  String? legacyKeyServer(String key) {
    super.legacyKeyServer(key);
    return server;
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
    return const RejoinDto(changed: true, applied: 3);
  }

  @override
  Future<SyncResultDto> uploadSession(SessionConfigDto cfg) {
    log.add('upload');
    return super.uploadSession(cfg);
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
}) async {
  final r = Rig();
  SharedPreferences.setMockInitialValues({
    ...prefs,
    if (secrets.containsKey(LegacyKeySecret.name)) 'hasLegacyKey': true,
  });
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
  r.secrets = SecretStore(r.settings, r.backend);
  r.engine = SignInEngine(r.log, rightKey: rightKey ?? key, data: data);
  r.engine.serverInfoResult = ServerInfoDto(
    signup: 'open',
    smtp: false,
    emailConfirmation: emailConfirmation,
    version: 't',
  );
  r.engine.joinCheckResult = JoinCheckDto(
    ask: ask,
    sameAccount: false,
    remoteTasks: 1,
    localTasks: 1,
  );
  r.engine.pendingUploadResult = pendingUpload;
  r.signIn = SignIn(
    engine: r.engine,
    settings: r.settings,
    secrets: r.secrets,
    deviceName: () async => 'Prio on Pixel 8',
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
        failsWith("That address isn't a Prio server."),
      );
    });

    test(
      'a legacy join link asks for the password and the next login uses its key',
      () async {
        final f = await fakes();
        expect(
          await f.signIn.redeemCode('prio://join?key=x'),
          const PasswordStep(server),
        );
        expect(f.log, isEmpty);
        expect(await f.signIn.login(server, email, 'pw'), done0);
        expect(f.log, contains('check right'));
        expect(f.backend.values['encryptionKey'], key);
      },
    );

    test('a pairing code signs in with its key', () async {
      final f = await fakes();
      expect(await f.signIn.redeemCode('prio://pair?x'), done0);
      expect(f.log.take(2), ['redeem', 'check right']);
    });

    // Rule 2: the key.
    test(
      'a legacy prio1 key of the same client id is used without asking',
      () async {
        final f = await fakes(
          prefs: {'lastClientId': id, 'serverUrl': server},
          secrets: {'prioKey': 'prio1:$id:$key'},
        );
        expect(await f.signIn.login(server, email, 'pw'), done0);
        expect(f.log, contains('join last=$id mode=null'));
        expect(f.backend.values.containsKey('prioKey'), isFalse);
        expect(f.settings.hasLegacyKey, isFalse);
        expect(f.backend.values['encryptionKey'], key);
      },
    );

    test(
      'a pre-0.3.0 install (a prio1 key, no lastClientId) rejoins its own account without the question',
      () async {
        final f = await fakes(
          secrets: {'prioKey': 'prio1:$id:$key'},
          ask: true,
        );
        expect(await f.signIn.login(server, email, 'pw'), done0);
        expect(f.log, contains('join last=$id mode=null'));
        expect(f.settings.lastClientId, id);
      },
    );

    test(
      'a legacy key goes with any stored account: deleting that account leaves the device local',
      () async {
        // A 0.3.x device signs up to a new account (its key's account is
        // another one).
        final f = await fakes(
          prefs: {'lastClientId': other},
          secrets: {'prioKey': 'prio1:$other:$key'},
          data: KeyFoundDto.noData,
        );
        expect(
          await f.signIn.signup(server, email, 'pw', null),
          const WordsStep('words of the new key'),
        );
        expect(await f.signIn.continueWith(SignInChoice.wordsSaved), done0);
        expect(f.backend.values.containsKey('prioKey'), isFalse);
        await forgetAccount(f.settings, f.secrets, dropPending: true);
        expect(f.settings.mode, DeviceMode.local);
      },
    );

    test('a prio1 key of another client id is refused', () async {
      final f = await fakes();
      expect(await f.signIn.login(server, email, 'pw'), const KeyStep(false));
      await expectLater(
        f.signIn.key('prio1:$other:$key'),
        failsWith('This prio1 key belongs to another account.'),
      );
    });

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
          'mode',
          'serverUrl',
          'session',
        ]);
        // The session is the last secret; the mode follows it.
        expect(f.log.sublist(f.log.length - 2), ['put session', 'put mode']);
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
          isA<PrioException>()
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
    test('the same account with no data asks to upload', () async {
      final f = await fakes(
        prefs: {
          'account': accountJson(id),
          'serverUrl': server,
          'lastClientId': id,
        },
        secrets: {'encryptionKey': key},
        data: KeyFoundDto.noData,
      );
      expect(await f.signIn.login(server, email, 'pw'), const UploadStep());
      expect(await f.signIn.continueWith(SignInChoice.upload), done0);
      expect(f.log, contains('upload'));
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
      f.engine.fail(
        'rejoin',
        err('invalid_input', 'invalid input: no tasks', 'no_tasks'),
      );
      await f.signIn.login(server, email, 'pw');
      expect(await f.signIn.key(key), const UploadStep());
    });

    test(
      'a join that needs a mode asks (rejoin only for a device that synced before)',
      () async {
        final f = await fakes();
        f.engine.fail(
          'joinSession',
          err('invalid_input', 'invalid input: x', 'choose_join'),
        );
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
        secrets: {
          'prioKey': 'prio1:$id:$key',
          PendingKeySecret.name: pendingJson(other, id, newRaw),
        },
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
      await f.signIn.login(server, email, 'pw');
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
      finish.complete(const SyncResultDto(changed: false));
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
          isA<PrioException>()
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

    test('a non-Prio address says so', () async {
      final f = await fakes();
      f.engine.fail(
        'login',
        err('account', 'the server answered HTTP 404', 'http_404'),
      );
      await expectLater(
        f.signIn.login(server, email, 'pw'),
        throwsA(
          isA<PrioException>()
              .having((e) => e.kind, 'kind', 'account')
              .having((e) => e.code, 'code', 'http_404')
              .having(
                (e) => e.message,
                'message',
                "That address isn't a Prio server.",
              ),
        ),
      );
      expect(f.stored, isEmpty);
    });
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
  });
}
