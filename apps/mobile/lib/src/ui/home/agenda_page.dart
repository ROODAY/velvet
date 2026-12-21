import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../../util/date_labels.dart';
import '../scope.dart';
import '../theme.dart';
import 'chips.dart';
import 'date_heading.dart';
import 'task_row.dart';

/// The Agenda tab: every open task with a date or a deadline, from every
/// list, by day (the core's agenda). One card, built lazily: it has no end.
/// No adding and no dragging; the order comes from the dates.
class AgendaPage extends StatelessWidget {
  const AgendaPage({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    return ListenableBuilder(
      listenable: Listenable.merge([scope.views, scope.sync]),
      builder: (context, _) {
        final page = _AgendaCard(
          view: scope.views.agenda,
          today: scope.views.today,
        );
        // Pull down to sync, on a synced device only.
        if (scope.settings.mode != DeviceMode.synced) return page;
        return RefreshIndicator(
          onRefresh: () => scope.sync.syncNow(reason: 'pull'),
          child: page,
        );
      },
    );
  }
}

/// One piece of the card, top to bottom.
sealed class _Piece {
  const _Piece();
}

class _Top extends _Piece {
  const _Top();
}

class _Heading extends _Piece {
  const _Heading(this.label);
  final String label;
}

class _NothingToday extends _Piece {
  const _NothingToday();
}

class _Row extends _Piece {
  const _Row(this.row, {required this.past});
  final AgendaRowDto row;
  final bool past;
}

class _End extends _Piece {
  const _End();
}

class _AgendaCard extends StatelessWidget {
  const _AgendaCard({required this.view, required this.today});

  final AgendaViewDto view;
  final String today;

  List<_Piece> _pieces() => [
    const _Top(),
    for (final d in view.days) ...[
      _Heading(headingLabel(d.heading, today)),
      if (d.rows.isEmpty && d.heading is HeadingDto_Today)
        const _NothingToday(),
      for (final r in d.rows) _Row(r, past: d.heading is HeadingDto_Past),
    ],
    const _End(),
  ];

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final card = cardColor(s);
    const radius = Radius.circular(28);
    final pieces = _pieces();
    return ListView.builder(
      padding: const EdgeInsets.fromLTRB(8, 12, 8, 24),
      itemCount: pieces.length,
      itemBuilder: (context, i) => switch (pieces[i]) {
        _Top() => Material(
          color: card,
          borderRadius: const BorderRadius.vertical(top: radius),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(24, 20, 12, 4),
            child: Semantics(
              header: true,
              child: const Text(
                'Agenda',
                style: TextStyle(fontSize: 18, fontWeight: FontWeight.bold),
              ),
            ),
          ),
        ),
        _Heading(:final label) => DateHeading(label, color: card),
        _NothingToday() => Material(
          color: card,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(24, 8, 24, 8),
            child: Text(
              'Nothing today',
              style: TextStyle(fontSize: 14, color: s.onSurfaceVariant),
            ),
          ),
        ),
        _Row(:final row, :final past) => Material(
          // A task with a date and a deadline on other days is here twice.
          key: ValueKey('${row.kind.name}:${row.task.id}'),
          color: card,
          child: AgendaRow(row, past: past, today: today),
        ),
        _End() => Material(
          color: card,
          borderRadius: const BorderRadius.vertical(bottom: radius),
          child: const SizedBox(height: 12),
        ),
      },
    );
  }
}

/// One agenda row: the normal task row with the agenda's chips. A date row
/// shows its time (if timed) and its deadline; a deadline row says
/// "Deadline" before the title, red once the day has passed. Under Past,
/// where days meet, a row shows its date. Every row names its list.
class AgendaRow extends StatelessWidget {
  const AgendaRow(
    this.row, {
    super.key,
    required this.past,
    required this.today,
  });

  final AgendaRowDto row;
  final bool past;
  final String today;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final now = VelvetScope.of(context).clock.now();
    final t = row.task;
    final deadlineRow = row.kind == AgendaKindDto.deadline;
    final chips = <Widget>[
      if (!deadlineRow) ...[
        if (t.when case final w? when past)
          DateChip(
            when: w,
            overdue: t.overdue,
            repeating: t.repeat != null,
            now: now,
            today: today,
          )
        else if (t.when case WhenDto_At(:final field0))
          TimeChip(at: field0, overdue: t.overdue, repeating: t.repeat != null)
        else if (t.repeat != null)
          // All-day: the heading is the date, so only the repeat is left.
          const RepeatChip(),
        if (t.deadline case final d?)
          DeadlineChip(deadline: d, now: now, today: today),
      ] else if (past)
        DeadlineChip(deadline: row.day, now: now, today: today),
      ListChip(name: row.listName),
    ];
    final passed = row.day.compareTo(today) < 0;
    return TaskRow(
      t,
      parentTitle: row.parentTitle,
      openSubtasks: row.openSubtasks,
      prefix: deadlineRow ? 'Deadline' : null,
      prefixColor: !deadlineRow
          ? null
          : passed
          ? s.error
          : row.day == today
          ? s.primary
          : s.onSurfaceVariant,
      chips: chips,
    );
  }
}
