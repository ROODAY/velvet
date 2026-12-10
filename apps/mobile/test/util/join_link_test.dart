import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:prio/src/util/join_link.dart';

/// A `prio1:` key whose JSON carries [u] (the server it was created on).
String keyFor(String u) =>
    'prio1:${base64Url.encode(utf8.encode(jsonEncode({'u': u, 'c': 'x', 's': 'y'}))).replaceAll('=', '')}';

void main() {
  group('buildJoinLink / parseJoinInput', () {
    test('round-trips a server URL holding ? and &', () {
      const server = 'https://tasks.example.com/sync?a=1&b=2';
      final key = keyFor('https://new.example.com/sync');
      final link = buildJoinLink(server, key);
      expect(
        link,
        'prio://join?server=${Uri.encodeComponent(server)}&key=$key',
      );
      expect(link, contains('server=https%3A%2F%2Ftasks.example.com'));
      expect(parseJoinInput(link), (server: server, key: key));
    });

    test("reads a bare key's URL for the fill-in", () {
      final key = keyFor('https://tasks.example.com/sync');
      expect(parseJoinInput(key), (
        server: 'https://tasks.example.com/sync',
        key: key,
      ));
    });

    test('drops whitespace inside a pasted key or link', () {
      final key = keyFor('https://tasks.example.com/sync');
      final broken =
          '  ${key.substring(0, 10)}\n ${key.substring(10, 30)}\t'
          '${key.substring(30)}\n';
      expect(parseJoinInput(broken), (
        server: 'https://tasks.example.com/sync',
        key: key,
      ));
      final link = buildJoinLink('https://tasks.example.com/sync', key);
      expect(
        parseJoinInput('${link.substring(0, 20)}\n${link.substring(20)} '),
        (server: 'https://tasks.example.com/sync', key: key),
      );
    });

    test('gives null for garbage', () {
      for (final t in [
        '',
        '   ',
        'hello',
        'https://tasks.example.com/sync',
        'prio://join?server=x',
        'prio://other?key=prio1:abc',
        'prio://join/path?key=prio1:abc',
        'prio2:abc',
      ]) {
        expect(parseJoinInput(t), isNull, reason: t);
      }
    });

    test("keeps a key whose URL can't be read, with no server", () {
      expect(parseJoinInput('prio1:@@@'), (server: null, key: 'prio1:@@@'));
      expect(parseJoinInput('prio://join?key=prio1:abc'), (
        server: null,
        key: 'prio1:abc',
      ));
    });
  });

  test('hostOf gives the host and port only', () {
    expect(hostOf('https://new.example.com/sync'), 'new.example.com');
    expect(hostOf('http://10.0.2.2:8080'), '10.0.2.2:8080');
  });
}
