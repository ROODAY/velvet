import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../scope.dart';
import '../theme.dart';
import 'completed_section.dart';
import 'empty_state.dart';
import 'reorderable_tasks.dart';
import 'task_row.dart';

/// A list with more rows than this is built lazily (and cannot be dragged).
const lazyListRows = 150;

/// One list: the card with its header and open tasks (subtasks indented), then
/// the Completed card. Everything comes from the engine's view, in its order.
class ListPage extends StatelessWidget {
  const ListPage(this.listKey, {super.key, this.onListChanged});

  final ListKeyDto listKey;

  /// Told the list's new key after a rename, so the pager keeps it selected.
  final ValueChanged<ListKeyDto>? onListChanged;

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    return ListenableBuilder(
      listenable: scope.views,
      builder: (context, _) {
        final ListViewDto view;
        try {
          view = scope.views.viewOf(listKey);
        } on PrioException {
          // The list went away under us (deleted on another device).
          return const SizedBox.shrink();
        }
        final nothingOpen = view.open.isEmpty;
        final rows = [
          for (final n in view.open) ...[
            (n.task, false),
            for (final sub in n.subtasks) (sub, true),
          ],
        ];
        if (rows.length > lazyListRows) {
          return _LazyListCard(
            title: view.list.name,
            rows: rows,
            completed: view.completed.isEmpty
                ? null
                : CompletedSection(tasks: view.completed),
            onSort: () => scope.actions.sortOrder(context, listKey),
            onMore: () async {
              final next = await scope.actions.listMenu(context, listKey);
              if (next != null && next != listKey) onListChanged?.call(next);
            },
          );
        }
        return _PageScroll(
          card: _ListCard(
            title: view.list.name,
            onSort: () => scope.actions.sortOrder(context, listKey),
            onMore: () async {
              final next = await scope.actions.listMenu(context, listKey);
              if (next != null && next != listKey) onListChanged?.call(next);
            },
            children: nothingOpen
                ? [
                    view.completed.isEmpty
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
                  ]
                : [
                    ReorderableTasks(
                      listKey: listKey,
                      open: view.open,
                      enabled: view.list.sort == SortModeDto.myOrder,
                    ),
                  ],
          ),
          completed: view.completed.isEmpty
              ? null
              : CompletedSection(tasks: view.completed),
        );
      },
    );
  }
}

/// The Starred tab: starred tasks across lists, flat, in the engine's order.
class StarredPage extends StatelessWidget {
  const StarredPage({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    return ListenableBuilder(
      listenable: scope.views,
      builder: (context, _) {
        final tasks = scope.views.starred;
        return _PageScroll(
          card: _ListCard(
            title: 'Starred',
            // The engine has one fixed order for starred tasks and no command
            // to change it, so there is no sort button here.
            children: tasks.isEmpty
                ? const [
                    EmptyState(
                      icon: Icons.star_border,
                      title: 'No starred tasks',
                      body:
                          'Mark important tasks with a star so you can easily find them here',
                    ),
                  ]
                : [for (final t in tasks) TaskRow(t, key: ValueKey(t.id))],
          ),
        );
      },
    );
  }
}

class _PageScroll extends StatelessWidget {
  const _PageScroll({required this.card, this.completed});

  final Widget card;
  final Widget? completed;

  @override
  Widget build(BuildContext context) {
    return ListView(
      padding: const EdgeInsets.fromLTRB(8, 12, 8, 96),
      children: [
        card,
        if (completed != null) ...[const SizedBox(height: 8), completed!],
      ],
    );
  }
}

class _ListCard extends StatelessWidget {
  const _ListCard({
    required this.title,
    required this.children,
    this.onSort,
    this.onMore,
  });

  final String title;
  final List<Widget> children;
  final VoidCallback? onSort;

  /// Null on the Starred tab, which has no list menu.
  final VoidCallback? onMore;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    return Material(
      color: cardColor(s),
      borderRadius: BorderRadius.circular(28),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: const EdgeInsets.only(bottom: 12),
        child: Column(
          children: [
            _CardHeader(title: title, onSort: onSort, onMore: onMore),
            ...children,
          ],
        ),
      ),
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

/// The list's card for a long list: the same look, built row by row as it
/// scrolls (a non-lazy Column of thousands of rows cannot be laid out in
/// time). Rows are not draggable here: a drag needs every row's position.
class _LazyListCard extends StatelessWidget {
  const _LazyListCard({
    required this.title,
    required this.rows,
    required this.completed,
    required this.onSort,
    required this.onMore,
  });

  final String title;
  final List<(TaskItemDto, bool)> rows;
  final Widget? completed;
  final VoidCallback onSort;
  final VoidCallback onMore;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final color = cardColor(s);
    const radius = Radius.circular(28);
    return CustomScrollView(
      slivers: [
        SliverPadding(
          padding: const EdgeInsets.fromLTRB(8, 12, 8, 96),
          sliver: SliverMainAxisGroup(
            slivers: [
              SliverToBoxAdapter(
                child: Material(
                  color: color,
                  borderRadius: const BorderRadius.vertical(top: radius),
                  child: _CardHeader(
                    title: title,
                    onSort: onSort,
                    onMore: onMore,
                  ),
                ),
              ),
              SliverList.builder(
                itemCount: rows.length,
                itemBuilder: (context, i) => Material(
                  color: color,
                  child: TaskRow(
                    rows[i].$1,
                    key: ValueKey(rows[i].$1.id),
                    isSubtask: rows[i].$2,
                  ),
                ),
              ),
              SliverToBoxAdapter(
                child: Material(
                  color: color,
                  borderRadius: const BorderRadius.vertical(bottom: radius),
                  child: const SizedBox(height: 12),
                ),
              ),
              if (completed != null) ...[
                const SliverToBoxAdapter(child: SizedBox(height: 8)),
                SliverToBoxAdapter(child: completed),
              ],
            ],
          ),
        ),
      ],
    );
  }
}
