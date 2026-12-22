import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/reminders/notifier.dart';

/// What [LocalNotifier] sends to the plugin's Android side.
void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('dexterous.com/flutter/local_notifications');
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

  // The plugin counts a repeating notification from package:clock's now, which
  // this app sets to the task's time. A plugin upgrade that stops reading the
  // clock would start every reminder an interval after arming: this fails then.
  test('a_repeating_one_counts_from_the_given_start', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    AndroidFlutterLocalNotificationsPlugin.registerWith();
    final calls = <MethodCall>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call);
      return call.method == 'initialize' ? true : null;
    });
    try {
      final n = LocalNotifier(FlutterLocalNotificationsPlugin());
      await n.init((_) {});
      final start = DateTime.utc(2026, 12, 21, 21);
      await n.repeat(7, 'Pills', 'id|1', start, 15, exact: true);
      final args =
          calls
                  .singleWhere(
                    (c) => c.method == 'periodicallyShowWithDuration',
                  )
                  .arguments
              as Map;
      expect(args['calledAt'], start.millisecondsSinceEpoch);
      expect(args['repeatIntervalMilliseconds'], 15 * 60000);
      expect((args['id'], args['payload']), (7, 'id|1'));
      final android = args['platformSpecifics'] as Map;
      expect(android['scheduleMode'], 'exactAllowWhileIdle');
      expect(android['channelId'], 'nag');
      // It sounds each time.
      expect(android['onlyAlertOnce'], isFalse);
    } finally {
      debugDefaultTargetPlatformOverride = null;
      messenger.setMockMethodCallHandler(channel, null);
    }
  });
}
