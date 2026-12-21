import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../../util/date_labels.dart';
import '../scope.dart';
import '../theme.dart';
import 'date_heading.dart';
import 'empty_state.dart';
import 'flip.dart';
import 'held.dart';
import 'reorderable_tasks.dart';
import 'task_row.dart';

/// One list: the card with its header and open tasks (subtasks indented), then
/// the Completed card, built lazily and draggable in My order (see
/// [ReorderableTasks]). Everything comes from the engine's view, in its order.
class ListPage extends StatelessWidget {
  const ListPage(this.listKey, {super.key, this.onListChanged});

  final ListKeyDto listKey;

  /// Told the list's new key after a rename, so the pager keeps it selected.
  final ValueChanged<ListKeyDto>? onListChanged;

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    return ListenableBuilder(
      listenable: Listenable.merge([scope.views, scope.sync]),
      builder: (context, _) {
        final ListViewDto view;
        try {
          view = scope.views.viewOf(listKey);
        } on VelvetException {
          // The list went away under us (deleted on another device).
          return const SizedBox.shrink();
        }
        final tasks = ReorderableTasks(
          listKey: listKey,
          open: view.open,
          today: scope.views.today,
          enabled: view.list.sort == SortModeDto.myOrder,
          header: _CardHeader(
            title: view.list.name,
            onSort: () => scope.actions.sortOrder(context, listKey),
            onMore: () async {
              final next = await scope.actions.listMenu(context, listKey);
              if (next != null && next != listKey) onListChanged?.call(next);
            },
          ),
          empty: view.open.isNotEmpty
              ? null
              : view.completed.isEmpty
              ? const EmptyState(
                  icon: Icons.task_alt,
                  title: 'No tasks yet',
                  body: 'Add your to-dos and keep track of them.',
                )
              : const EmptyState(
                  icon: Icons.check_circle_outline,
                  title: 'All tasks completed',
                  body: 'Nice work!',
                ),
          completed: view.completed,
        );
        // Pull down to sync, on a synced device only.
        if (scope.settings.mode != DeviceMode.synced) return tasks;
        return RefreshIndicator(
          onRefresh: () => scope.sync.syncNow(reason: 'pull'),
          child: tasks,
        );
      },
    );
  }
}

/// The Starred tab: starred tasks across lists, flat, in Starred's sort (the
/// engine's, with date headings for Date and Deadline).
class StarredPage extends StatelessWidget {
  const StarredPage({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    return ListenableBuilder(
      listenable: Listenable.merge([scope.views, scope.sync]),
      builder: (context, _) {
        final page = _StarredRows(
          nodes: scope.views.starred.open,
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

/// The Starred tab's rows, with the held copies (see [HeldRows]).
class _StarredRows extends StatefulWidget {
  const _StarredRows({required this.nodes, required this.today});

  final List<TaskNodeDto> nodes;

  /// Today as YYYY-MM-DD, for the headings' labels.
  final String today;

  @override
  State<_StarredRows> createState() => _StarredRowsState();
}

class _StarredRowsState extends State<_StarredRows> {
  HeldRows? _held;
  List<TaskNodeDto> _rows = const [];

  /// The rows' ids: a new list only when the rows change, since a new one is
  /// a change to slide (see [FlipScope]).
  List<Object> _ids = const [];

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final c = VelvetScope.of(context).held;
    if (identical(_held?.controller, c)) return;
    _held?.controller.removeListener(_heldChanged);
    _held = HeldRows(c);
    c.addListener(_heldChanged);
    _merge();
  }

  @override
  void didUpdateWidget(_StarredRows old) {
    super.didUpdateWidget(old);
    if (!identical(old.nodes, widget.nodes) || old.today != widget.today) {
      _merge();
    }
  }

  @override
  void dispose() {
    _held?.controller.removeListener(_heldChanged);
    super.dispose();
  }

  /// A hold started or ended: redrawn only when it touches this list.
  void _heldChanged() {
    if (_held!.touched) setState(_merge);
  }

  void _merge() {
    _rows = _held!.update(widget.nodes);
    _ids = [
      for (final n in _rows) ...[
        if (n.heading case final h?) 'heading:${headingLabel(h, widget.today)}',
        n.task.id,
      ],
    ];
  }

  @override
  Widget build(BuildContext context) {
    final copies = _held!.copies;
    final card = cardColor(Theme.of(context).colorScheme);
    return FlipScope(
      ids: _ids,
      child: _PageScroll(
        card: _ListCard(
          title: 'Starred',
          // Starred has a sort but no menu: it can't be renamed or deleted.
          onSort: () =>
              VelvetScope.of(context).actions.starredSortOrder(context),
          children: _rows.isEmpty
              ? [
                  Material(
                    color: card,
                    child: const EmptyState(
                      icon: Icons.star_border,
                      title: 'No starred tasks',
                      body:
                          'Mark important tasks with a star so you can easily find them here',
                    ),
                  ),
                ]
              : [
                  for (final n in _rows) ...[
                    if (n.heading case final h?)
                      FlipBox(
                        key: ValueKey(
                          'heading:${headingLabel(h, widget.today)}',
                        ),
                        flipKey: 'heading:${headingLabel(h, widget.today)}',
                        child: DateHeading(
                          headingLabel(h, widget.today),
                          color: card,
                        ),
                      ),
                    FlipBox(
                      key: ValueKey(n.task.id),
                      flipKey: n.task.id,
                      child: Material(
                        color: card,
                        child: TaskRow(
                          n.task,
                          held: copies.contains(n.task.id),
                        ),
                      ),
                    ),
                  ],
                ],
        ),
      ),
    );
  }
}

/// The Starred tab's scroll view: short, so a plain list.
class _PageScroll extends StatelessWidget {
  const _PageScroll({required this.card});

  final Widget card;

  @override
  Widget build(BuildContext context) {
    return ListView(
      padding: const EdgeInsets.fromLTRB(8, 12, 8, 96),
      children: [card],
    );
  }
}

/// The card in pieces: its top with the header, [children] (each paints the
/// card's colour, so a row's slide moves its piece of the card), and its end,
/// which slides with the rows (see [FlipScope]).
class _ListCard extends StatelessWidget {
  const _ListCard({required this.title, required this.children, this.onSort});

  final String title;
  final List<Widget> children;
  final VoidCallback? onSort;

  @override
  Widget build(BuildContext context) {
    final card = cardColor(Theme.of(context).colorScheme);
    const radius = Radius.circular(28);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Material(
          color: card,
          borderRadius: const BorderRadius.vertical(top: radius),
          child: _CardHeader(title: title, onSort: onSort),
        ),
        ...children,
        FlipBox(
          flipKey: FlipAfter.cardEnd,
          child: Material(
            key: const ValueKey('card-end'),
            color: card,
            borderRadius: const BorderRadius.vertical(bottom: radius),
            child: const SizedBox(height: 12),
          ),
        ),
      ],
    );
  }
}

/// The card's title row with its sort and menu buttons.
class _CardHeader extends StatelessWidget {
  const _CardHeader({required this.title, this.onSort, this.onMore});

  final String title;
  final VoidCallback? onSort;
  final VoidCallback? onMore;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 12, 12, 4),
      child: Row(
        children: [
          Expanded(
            child: Semantics(
              header: true,
              child: Text(
                title,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  fontSize: 18,
                  fontWeight: FontWeight.bold,
                ),
              ),
            ),
          ),
          if (onSort != null)
            IconButton(
              tooltip: 'Change sort order',
              onPressed: onSort,
              icon: const Icon(Icons.swap_vert),
            ),
          if (onMore != null)
            IconButton(
              tooltip: 'More options',
              onPressed: onMore,
              icon: const Icon(Icons.more_vert),
            ),
        ],
      ),
    );
  }
}
