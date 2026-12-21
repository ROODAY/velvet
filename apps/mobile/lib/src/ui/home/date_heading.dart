import 'package:flutter/material.dart';

/// A date group's heading in a card ("Past", "Today", "Sat, Dec 19"): Past
/// in red, Today in the primary colour. Paints the card's [color].
class DateHeading extends StatelessWidget {
  const DateHeading(this.label, {super.key, required this.color});

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final text = switch (label) {
      'Past' => s.error,
      'Today' => s.primary,
      _ => s.onSurfaceVariant,
    };
    return Material(
      color: color,
      child: Padding(
        padding: const EdgeInsetsDirectional.fromSTEB(24, 12, 12, 4),
        child: Text(
          label,
          style: TextStyle(
            fontSize: 12,
            fontWeight: FontWeight.w500,
            color: text,
          ),
        ),
      ),
    );
  }
}
