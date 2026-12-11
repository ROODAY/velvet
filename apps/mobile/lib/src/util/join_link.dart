import 'dart:convert';

/// The link (and QR payload) that joins another device:
/// `prio://join?server=<url-encoded>&key=<key>`.
String buildJoinLink(String server, String key) =>
    'prio://join?server=${Uri.encodeComponent(server)}&key=$key';

/// The server URL inside a `prio1:` key (URL-safe base64 of JSON with `u`),
/// or null if it cannot be read. For the fill-in only; the core validates
/// keys.
String? _keyServerUrl(String key) {
  try {
    var b64 = key.substring('prio1:'.length);
    b64 = b64.padRight((b64.length + 3) ~/ 4 * 4, '=');
    final json = jsonDecode(utf8.decode(base64Url.decode(b64)));
    final u = json is Map ? json['u'] : null;
    return u is String ? u : null;
  } on Object {
    return null;
  }
}

/// What was pasted or scanned into the key field: a `prio://join` link or a
/// bare `prio1:` key (whose URL is read for the server fill-in). Whitespace
/// anywhere is dropped (keys and links hold none). Null for anything else;
/// the core reports what is wrong with a key.
({String? server, String key})? parseJoinInput(String text) {
  final t = text.replaceAll(RegExp(r'\s+'), '');
  if (t.startsWith('prio1:')) return (server: _keyServerUrl(t), key: t);
  if (!t.startsWith('prio://')) return null;
  final Uri url;
  try {
    url = Uri.parse(t);
  } on FormatException {
    return null;
  }
  if (url.host != 'join' || (url.path != '' && url.path != '/')) return null;
  final Map<String, String> query;
  try {
    query = url.queryParameters;
  } on Object {
    return null;
  }
  final key = query['key'];
  if (key == null || key.isEmpty) return null;
  final server = query['server'];
  return (server: server == null || server.isEmpty ? null : server, key: key);
}

/// The host (and port) of a server URL, for messages.
String hostOf(String url) {
  final rest = url.contains('://') ? url.split('://')[1] : url;
  return rest.split(RegExp(r'[/?#]')).first;
}
