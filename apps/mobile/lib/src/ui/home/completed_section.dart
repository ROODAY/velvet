import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../theme.dart';
import 'task_row.dart';

/// "Completed (N)" in its own card, collapsed until tapped.
class CompletedSection extends StatefulWidget {
  const CompletedSection({super.key, required this.tasks});

  final List<TaskItemDto> tasks;

  @override
  State<CompletedSection> createState() => _CompletedSectionState();
}

class _CompletedSectionState extends State<CompletedSection> {
  bool _open = false;

  /// How many rows are built: all at once would stall a long history.
  int _shown = 100;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    return Material(
      color: cardColor(s),
      borderRadius: BorderRadius.circular(28),
      clipBehavior: Clip.antiAlias,
      child: Column(
        children: [
          InkWell(
            onTap: () => setState(() => _open = !_open),
            child: Semantics(
              button: true,
              expanded: _open,
              child: Padding(
                padding: const EdgeInsets.fromLTRB(24, 20, 20, 20),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        'Completed (${widget.tasks.length})',
                        style: Theme.of(context).textTheme.titleMedium
                            ?.copyWith(fontWeight: FontWeight.w400),
                      ),
                    ),
                    Icon(_open ? Icons.expand_less : Icons.expand_more),
                  ],
                ),
              ),
            ),
          ),
          if (_open)
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: Column(
                children: [
                  for (final t in widget.tasks.take(_shown)) TaskRow(t),
                  if (widget.tasks.length > _shown)
                    TextButton(
                      onPressed: () => setState(() => _shown += 200),
                      child: const Text('Show more'),
                    ),
                ],
              ),
            ),
        ],
      ),
    );
  }
}
