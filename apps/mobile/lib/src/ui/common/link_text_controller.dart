import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';

import '../../util/links.dart';

/// A text field's controller that shows the http and https links in its text
/// as links. A tap on one opens it while the field isn't being edited; once it
/// is, a tap puts the cursor there, as in any text.
class LinkTextController extends TextEditingController {
  LinkTextController({super.text, required this.focus, required this.onOpen});

  /// The field's focus node.
  final FocusNode focus;
  final void Function(Uri uri) onOpen;

  /// What the field's `readOnly` must be, rebuilt when [focus] changes:
  /// Flutter allows links only in a read-only field, so one with links is
  /// read-only until it gets the focus.
  bool get readOnly => !focus.hasFocus && findLinks(text).isNotEmpty;

  /// One per link of [_tapsFor] while the field isn't being edited. Kept
  /// between builds, so a rebuild during a tap doesn't lose the tap.
  final _taps = <TapGestureRecognizer>[];
  String? _tapsFor;

  void _dropTaps() {
    _tapsFor = null;
    for (final t in _taps) {
      t.dispose();
    }
    _taps.clear();
  }

  @override
  void dispose() {
    _dropTaps();
    super.dispose();
  }

  @override
  TextSpan buildTextSpan({
    required BuildContext context,
    TextStyle? style,
    required bool withComposing,
  }) {
    final links = findLinks(text);
    if (focus.hasFocus) {
      _dropTaps();
    } else if (_tapsFor != text) {
      _dropTaps();
      _tapsFor = text;
      for (final l in links) {
        _taps.add(TapGestureRecognizer()..onTap = () => onOpen(l.uri));
      }
    }
    if (links.isEmpty) {
      return super.buildTextSpan(
        context: context,
        style: style,
        withComposing: withComposing,
      );
    }
    final color = Theme.of(context).colorScheme.primary;
    final spans = <TextSpan>[];
    var at = 0;
    for (final (i, l) in links.indexed) {
      if (l.start > at) spans.add(TextSpan(text: text.substring(at, l.start)));
      spans.add(
        TextSpan(
          text: text.substring(l.start, l.end),
          recognizer: focus.hasFocus ? null : _taps[i],
          style: TextStyle(
            color: color,
            decoration: TextDecoration.underline,
            decorationColor: color,
          ),
        ),
      );
      at = l.end;
    }
    if (at < text.length) spans.add(TextSpan(text: text.substring(at)));
    return TextSpan(style: style, children: spans);
  }
}
