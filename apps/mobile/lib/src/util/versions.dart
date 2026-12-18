enum OlderSide { app, server }

/// Which of the two is behind when the app's and the server's versions differ
/// (by any part); null when they are the same, or one can't be read.
OlderSide? olderSide(String app, String server) {
  if (app == server) return null;
  final a = _parts(app), s = _parts(server);
  if (a == null || s == null) return null;
  for (var i = 0; i < 3; i++) {
    if (a[i] != s[i]) return a[i] < s[i] ? OlderSide.app : OlderSide.server;
  }
  // Only a suffix differs ("1.0.0-rc.1"): the one that has it came first.
  return app.length > server.length ? OlderSide.app : OlderSide.server;
}

List<int>? _parts(String version) {
  final m = RegExp(r'^(\d+)\.(\d+)\.(\d+)').firstMatch(version);
  return m == null ? null : [for (var i = 1; i <= 3; i++) int.parse(m[i]!)];
}
