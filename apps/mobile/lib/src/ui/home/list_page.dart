import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/settings.dart';
import '../scope.dart';
import '../theme.dart';
import 'completed_section.dart';
import 'empty_state.dart';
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
          completed: view.completed.isEmpty
              ? null
              : CompletedSection(tasks: view.completed),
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

/// The Starred tab: starred tasks across lists, flat, in the engine's order.
class StarredPage extends StatelessWidget {
  const StarredPage({super.key});

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    return ListenableBuilder(
      listenable: Listenable.merge([scope.views, scope.sync]),
      builder: (context, _) {
        final tasks = scope.views.starred;
        final page = _PageScroll(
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

class _ListCard extends StatelessWidget {
  const _ListCard({required this.title, required this.children});

  final String title;
  final List<Widget> children;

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
            _CardHeader(title: title),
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
