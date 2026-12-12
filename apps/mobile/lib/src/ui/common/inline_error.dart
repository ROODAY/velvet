import 'package:flutter/material.dart';

/// An error under a field or a form, in the error colour, read out when it
/// appears.
class InlineError extends StatelessWidget {
  const InlineError(this.text, {super.key});
  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.only(top: 12),
    child: Semantics(
      liveRegion: true,
      child: Text(
        text,
        style: TextStyle(color: Theme.of(context).colorScheme.error),
      ),
    ),
  );
}
