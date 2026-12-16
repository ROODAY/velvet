import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/util/links.dart';

List<String> found(String text) => [
  for (final l in findLinks(text)) text.substring(l.start, l.end),
];

void main() {
  // The same cases as the web's lib/links.test.ts.
  for (final (text, links) in [
    ('no link here', <String>[]),
    ('https://a.example', ['https://a.example']),
    (
      'see http://a.example/x?y=1#z and HTTPS://B.example now',
      ['http://a.example/x?y=1#z', 'HTTPS://B.example'],
    ),
    // Punctuation after a link isn't part of it.
    ('(https://a.example/x), then.', ['https://a.example/x']),
    ('Read https://a.example/x.', ['https://a.example/x']),
    ('"https://a.example/x"!', ['https://a.example/x']),
    (
      'https://en.example/wiki/Velvet_(fabric)',
      ['https://en.example/wiki/Velvet_(fabric)'],
    ),
    ('<https://a.example/x>', ['https://a.example/x']),
    ('line\nhttps://a.example\nline', ['https://a.example']),
    // Only http and https, and only with a host.
    ('javascript:alert(1) file:///c:/x ftp://a.example', <String>[]),
    ('https:// http://. mailto:a@b.example', <String>[]),
    ('xhttps://a.example', <String>[]),
  ]) {
    test('links in ${text.replaceAll('\n', ' ')}', () {
      expect(found(text), links);
      for (final l in findLinks(text)) {
        expect(l.uri.scheme, anyOf('http', 'https'));
        expect(l.uri.host, isNotEmpty);
      }
    });
  }
}
