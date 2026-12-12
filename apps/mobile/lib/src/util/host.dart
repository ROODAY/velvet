/// The host (and port) of a server URL, for messages.
String hostOf(String url) {
  final rest = url.contains('://') ? url.split('://')[1] : url;
  return rest.split(RegExp(r'[/?#]')).first;
}
