import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

const _channel = MethodChannel('app.velvettasks/tz');

/// Puts a secret (the key's words or raw form, a setup code, a token) on the
/// clipboard marked sensitive, so Android 13+ doesn't preview it (MainActivity's
/// `copySensitive`). If the channel fails, a plain copy. Never logs [text].
Future<void> copySecret(String text) async {
  try {
    await _channel
        .invokeMethod<void>('copySensitive', {'text': text})
        .timeout(const Duration(seconds: 2));
    return;
  } on TimeoutException {
    // No answer within 2 s: the native call is still running and sets the
    // sensitive clip itself. A plain copy now could land after it and
    // replace it.
    return;
  } on PlatformException {
    // No activity: a plain copy is still better than none.
  } on MissingPluginException {
    // An older app without the channel.
  }
  await Clipboard.setData(ClipboardData(text: text));
}

/// Copy: puts [text] on the clipboard ([secret]: marked sensitive, see
/// [copySecret]) and says "Copied" for 2 s. A failed copy says nothing: the
/// text is on screen to write down.
class CopyButton extends StatefulWidget {
  const CopyButton({
    super.key,
    required this.text,
    this.secret = false,
    this.label = 'Copy',
  });

  final String text;
  final bool secret;
  final String label;

  @override
  State<CopyButton> createState() => _CopyButtonState();
}

class _CopyButtonState extends State<CopyButton> {
  bool _copied = false;
  Timer? _timer;

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _copy() async {
    try {
      if (widget.secret) {
        await copySecret(widget.text);
      } else {
        await Clipboard.setData(ClipboardData(text: widget.text));
      }
    } on Object {
      return;
    }
    if (!mounted) return;
    setState(() => _copied = true);
    _timer?.cancel();
    _timer = Timer(const Duration(seconds: 2), () {
      if (mounted) setState(() => _copied = false);
    });
  }

  @override
  Widget build(BuildContext context) => TextButton.icon(
    onPressed: _copy,
    icon: const Icon(Icons.copy),
    label: Text(_copied ? 'Copied' : widget.label),
  );
}
