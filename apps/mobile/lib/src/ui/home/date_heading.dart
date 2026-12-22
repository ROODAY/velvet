import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../../util/date_labels.dart';

/// The key of a group's heading in a list: by the group, as a priority of the
/// user's own can be spelled as another heading.
String headingKey(HeadingDto h) => switch (h) {
  HeadingDto_Priority(field0: null) => 'heading:no priority',
  HeadingDto_Priority(:final field0?) => 'heading:priority:$field0',
  _ => 'heading:$h',
};

/// A group's heading in a card ("Past", "Today", "Sat, Dec 19", "High"): Past
/// in red, Today in the primary colour. Paints the card's [color].
class DateHeading extends StatelessWidget {
  const DateHeading(
    this.heading, {
    super.key,
    required this.today,
    required this.color,
  });

  final HeadingDto heading;

  /// Today as YYYY-MM-DD, for the label.
  final String today;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final text = switch (heading) {
      HeadingDto_Past() => s.error,
      HeadingDto_Today() => s.primary,
      _ => s.onSurfaceVariant,
    };
    return Material(
      color: color,
      child: Padding(
        padding: const EdgeInsetsDirectional.fromSTEB(24, 12, 12, 4),
        child: Text(
          headingLabel(heading, today),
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
