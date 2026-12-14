import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/account/device_name.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('Pixel 8', () {
    expect(deviceName('Pixel 8'), 'Velvet on Pixel 8');
    expect(deviceName('  samsung SM-S918B '), 'Velvet on samsung SM-S918B');
  });

  test('a long model is cut to 100 characters', () {
    final name = deviceName('X' * 300);
    expect(name, hasLength(100));
    expect(name, startsWith('Velvet on XXX'));
  });

  test('null is Android', () {
    expect(deviceName(null), 'Velvet on Android');
  });

  test('blank is Android', () {
    expect(deviceName(''), 'Velvet on Android');
    expect(deviceName('   '), 'Velvet on Android');
  });

  group('currentDeviceName', () {
    const channel = MethodChannel('app.velvettasks/tz');
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    tearDown(() => messenger.setMockMethodCallHandler(channel, null));

    test('asks the channel for the model', () async {
      messenger.setMockMethodCallHandler(channel, (call) async {
        expect(call.method, 'getDeviceModel');
        return 'Pixel 8';
      });
      expect(await currentDeviceName(), 'Velvet on Pixel 8');
    });

    test('a failing channel is Android', () async {
      messenger.setMockMethodCallHandler(
        channel,
        (_) async => throw PlatformException(code: 'boom'),
      );
      expect(await currentDeviceName(), 'Velvet on Android');
    });

    test('no handler is Android', () async {
      expect(await currentDeviceName(), 'Velvet on Android');
    });
  });
}
