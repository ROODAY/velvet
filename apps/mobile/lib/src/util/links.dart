final _url = RegExp(
  r'(?<![A-Za-z0-9])https?://[^\s<>"“”]+',
  caseSensitive: false,
);

/// Punctuation that ends a sentence, not a link.
const _ending = '.,;:!?\'*_';
const _brackets = {')': '(', ']': '[', '}': '{'};

/// The http and https links in [text], by position. The web's `findLinks`.
List<({int start, int end, Uri uri})> findLinks(String text) {
  final out = <({int start, int end, Uri uri})>[];
  for (final m in _url.allMatches(text)) {
    var url = m[0]!;
    while (url.isNotEmpty) {
      final last = url[url.length - 1];
      final opening = _brackets[last];
      // A closing bracket belongs to the link only if it was opened in it.
      final drop = opening == null
          ? _ending.contains(last)
          : last.allMatches(url).length > opening.allMatches(url).length;
      if (!drop) break;
      url = url.substring(0, url.length - 1);
    }
    final uri = Uri.tryParse(url);
    if (uri == null || uri.host.isEmpty) continue;
    out.add((start: m.start, end: m.start + url.length, uri: uri));
  }
  return out;
}
