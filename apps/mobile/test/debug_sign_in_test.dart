import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/signin.dart';
import 'package:velvet/src/debug_sign_in.dart';

const _code = 'velvettasks://pair?server=x&key=secret';

void main() {
  late Directory dir;
  late File file;
  late List<String> logged;
  late DebugPrintCallback printer;

  setUp(() {
    dir = Directory.systemTemp.createTempSync('velvet-e2e-');
    file = File('${dir.path}/e2e-setup-code');
    logged = [];
    printer = debugPrint;
    debugPrint = (m, {wrapWidth}) => logged.add(m ?? '');
  });
  tearDown(() {
    debugPrint = printer;
    dir.deleteSync(recursive: true);
  });

  test('without a code it does nothing', () async {
    await signInForE2e((_) => fail('nothing to redeem'), dir);
    expect(logged, isEmpty);
  });

  test(
    'the code is used once: its file is gone before it is redeemed',
    () async {
      file.writeAsStringSync('$_code\n');
      final redeemed = <String>[];
      await signInForE2e((code) async {
        expect(file.existsSync(), isFalse);
        redeemed.add(code);
        return const DoneStep(0);
      }, dir);
      expect(redeemed, [_code]);
      expect(logged, ['e2e sign-in: DoneStep']);
    },
  );

  test(
    'a refused code is gone too, and neither it nor the error is logged',
    () async {
      file.writeAsStringSync(_code);
      await signInForE2e((code) async => throw StateError('bad $code'), dir);
      expect(file.existsSync(), isFalse);
      expect(logged, ['e2e sign-in failed: StateError']);
    },
  );
}
