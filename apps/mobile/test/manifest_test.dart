import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  // The engine is one process-wide singleton: no component may run in its own
  // process, or a background run would open a second store.
  test('manifest_has_no_android_process', () {
    final manifest = File('android/app/src/main/AndroidManifest.xml');
    expect(manifest.existsSync(), isTrue);
    final text = manifest.readAsStringSync();
    expect(RegExp(r'android:process\s*=').hasMatch(text), isFalse);
  });

  // flutter_secure_storage's key lives in the Keystore, which a backup does
  // not carry: a restored encrypted file can never be read again. The task
  // database and settings also stay off Google's servers.
  group('backup is off', () {
    final text = File(
      'android/app/src/main/AndroidManifest.xml',
    ).readAsStringSync();

    test('manifest_disables_auto_backup', () {
      expect(text, contains('android:allowBackup="false"'));
      expect(text, contains('android:fullBackupContent="@xml/backup_rules"'));
      expect(
        text,
        contains('android:dataExtractionRules="@xml/data_extraction_rules"'),
      );
    });

    for (final (file, tags) in [
      ('backup_rules.xml', ['full-backup-content']),
      ('data_extraction_rules.xml', ['cloud-backup', 'device-transfer']),
    ]) {
      test('${file}_excludes_every_domain', () {
        final xml = File(
          'android/app/src/main/res/xml/$file',
        ).readAsStringSync();
        for (final t in tags) {
          expect(xml, contains('<$t>'));
        }
        // Every section excludes root, files, databases, shared prefs and
        // external storage, and includes nothing.
        expect(xml, isNot(contains('<include')));
        final per = tags.length;
        for (final d in [
          'root',
          'file',
          'database',
          'sharedpref',
          'external',
        ]) {
          expect(
            RegExp('<exclude domain="$d" path="[.]"/>').allMatches(xml),
            hasLength(per),
            reason: d,
          );
        }
      });
    }
  });
}
