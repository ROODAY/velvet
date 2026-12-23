import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../scope.dart';
import '../theme.dart';
import 'chips.dart';
import 'date_heading.dart';
import 'held.dart';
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
  const _Heading(this.heading);
  final HeadingDto heading;
}

class _NothingToday extends _Piece {
  const _NothingToday();
}

class _Row extends _Piece {
  const _Row(this.row, {required this.past, required this.held});
  final AgendaRowDto row;
  final bool past;
  final bool held;
}

class _End extends _Piece {
  const _End();
}

/// [next]'s days with the rows of [prev] whose task is [held] and missing
/// from [next] put back where they were (a task's date and deadline rows
/// both), their day too if it went; the successors of held tasks hidden.
List<AgendaDayDto> _withHeld(
  List<AgendaDayDto> prev,
  List<AgendaDayDto> next,
  Map<String, Held> held,
) {
  if (held.isEmpty) return next;
  final inNext = {
    for (final d in next)
      for (final r in d.rows) r.task.id,
  };
  bool kept(AgendaRowDto r) =>
      held.containsKey(r.task.id) && !inNext.contains(r.task.id);
  final successors = successorsOf(held);
  if (!prev.any((d) => d.rows.any(kept)) && !successors.any(inNext.contains)) {
    return next;
  }
  final before = {for (final d in prev) d.heading: d.rows};
  final now = {for (final d in next) d.heading: d.rows};
  final days = keepInPlace(
    prev,
    next,
    (d) => d.heading,
    (d) => d.rows.any(kept),
  );
  final out = <AgendaDayDto>[];
  for (final d in days) {
    final rows = [
      for (final r in keepInPlace(
        before[d.heading] ?? const <AgendaRowDto>[],
        now[d.heading] ?? const <AgendaRowDto>[],
        (r) => '${r.kind.name}:${r.task.id}',
        kept,
      ))
        if (!successors.contains(r.task.id)) r,
    ];
    // A day left with only a hidden successor goes; Today stays.
    if (rows.isNotEmpty || d.heading is HeadingDto_Today) {
      out.add(AgendaDayDto(heading: d.heading, rows: rows));
    }
  }
  return out;
}

/// The agenda's card, with the rows just completed here held a moment (see
/// [HeldController]).
class _AgendaCard extends StatefulWidget {
  const _AgendaCard({required this.view, required this.today});

  final AgendaViewDto view;
  final String today;

  @override
  State<_AgendaCard> createState() => _AgendaCardState();
}

class _AgendaCardState extends State<_AgendaCard> {
  HeldController? _held;

  /// The days drawn: the agenda's, with the held rows.
  List<AgendaDayDto> _days = const [];

  /// The ids of the held tasks drawn.
  Set<String> _copies = const {};

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final c = VelvetScope.of(context).held;
    if (identical(_held, c)) return;
    _held?.removeListener(_heldChanged);
    _held = c..addListener(_heldChanged);
    _merge();
  }

  @override
  void didUpdateWidget(_AgendaCard old) {
    super.didUpdateWidget(old);
    if (!identical(old.view, widget.view)) _merge();
  }

  @override
  void dispose() {
    _held?.removeListener(_heldChanged);
    super.dispose();
  }

  void _heldChanged() => setState(_merge);

  void _merge() {
    final next = widget.view.days;
    _days = _withHeld(_days, next, _held!.held);
    if (identical(_days, next)) {
      _copies = const {};
      return;
    }
    final inNext = {
      for (final d in next)
        for (final r in d.rows) r.task.id,
    };
    _copies = {
      for (final d in _days)
        for (final r in d.rows)
          if (!inNext.contains(r.task.id)) r.task.id,
    };
  }

  List<_Piece> _pieces() => [
    const _Top(),
    for (final d in _days) ...[
      _Heading(d.heading),
      if (d.rows.isEmpty && d.heading is HeadingDto_Today)
        const _NothingToday(),
      for (final r in d.rows)
        _Row(
          r,
          past: d.heading is HeadingDto_Past,
          held: _copies.contains(r.task.id),
        ),
    ],
    const _End(),
  ];

  @override
  Widget build(BuildContext context) {
    final today = widget.today;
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
        _Heading(:final heading) => DateHeading(
          heading,
          today: today,
          color: card,
        ),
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
        _Row(:final row, :final past, :final held) => Material(
          // A task with a date and a deadline on other days is here twice.
          key: ValueKey('${row.kind.name}:${row.task.id}'),
          color: card,
          child: AgendaRow(row, past: past, today: today, held: held),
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
    this.held = false,
  });

  final AgendaRowDto row;
  final bool past;
  final String today;

  /// Just completed here, kept a moment (see [TaskRow.held]).
  final bool held;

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
            nagging: t.nag != null,
            now: now,
            today: today,
          )
        else if (t.when case WhenDto_At(:final field0))
          TimeChip(
            at: field0,
            overdue: t.overdue,
            repeating: t.repeat != null,
            nagging: t.nag != null,
          )
        else if (t.repeat != null || t.nag != null)
          // All-day: the heading is the date, so only these are left.
          MarksChip(repeating: t.repeat != null, nagging: t.nag != null),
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
      held: held,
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
