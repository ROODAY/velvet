@Timeout(Duration(minutes: 5))
library;

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/rust/api/types.dart';

import 'rig.dart';
import 'support.dart';
import 'test_log.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  // Without a setup code (a plain `flutter test integration_test`), only the
  // local part: the engine opens and keeps a task. With one (`tool/e2e.sh
  // smoke`), the phone signs in to the CLI's account, which holds "From
  // CLI", keeping both sides' tasks.
  loggedTestWidgets('opens_adds_syncs', (tester) async {
    final r = await bootRig();
    await r.add('From phone');

    final code = e2eCode();
    if (code != null) {
      await r.signInWithCode(
        code,
        choice: const SignInChoice.join(JoinModeDto.merge),
      );
      await r.syncSession();
    }

    expect(r.open(), contains('From phone'));
    if (code != null) {
      expect(r.open(), contains('From CLI'));
    }
  });
}
