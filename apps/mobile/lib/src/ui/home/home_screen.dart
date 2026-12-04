import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';

import '../../rust/api/types.dart';
import '../scope.dart';
import 'list_page.dart';
import 'sync_indicator.dart';

/// Tab 0 is Starred, then one tab per list in the engine's order, then
/// "New list", which is a button that looks like a tab, not a page.
class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key});

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

// Selection sentinels: the Starred tab, and "nothing chosen yet".
final Object _starredTab = Object();
final Object _firstList = Object();

class _HomeScreenState extends State<HomeScreen> with TickerProviderStateMixin {
  TabController? _controller;
  Object _selected = _firstList;
  int _count = -1;
  bool _opening = false;
  List<ListSummaryDto> _lists = const [];

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  int _indexOf(List<ListSummaryDto> lists) {
    if (identical(_selected, _starredTab)) return 0;
    if (_selected is ListKeyDto) {
      final i = lists.indexWhere((l) => l.key == _selected);
      if (i >= 0) return i + 1;
    }
    return lists.isEmpty ? 0 : 1;
  }

  /// Keeps the controller's length at starred + lists + new-list.
  void _ensureController(List<ListSummaryDto> lists) {
    final n = lists.length + 2;
    final index = _indexOf(lists);
    if (_controller != null && _count == n) return;
    final old = _controller;
    old?.removeListener(_onTab);
    _count = n;
    _controller = TabController(length: n, vsync: this, initialIndex: index)
      ..addListener(_onTab);
    if (old != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) => old.dispose());
    }
  }

  void _onTab() {
    final c = _controller!;
    final lists = _lists;
    if (c.index == c.length - 1) {
      // "New list" is a button, not a page: step back and open the screen.
      if (_opening) return;
      _opening = true;
      WidgetsBinding.instance.addPostFrameCallback((_) async {
        if (!mounted) return;
        c.index = _indexOf(lists);
        await _openNewList();
        _opening = false;
      });
      return;
    }
    final i = c.index;
    final next = i == 0 ? _starredTab : lists[i - 1].key;
    if (next != _selected) setState(() => _selected = next);
  }

  Future<void> _openNewList() async {
    final scope = PrioScope.of(context);
    final key = await context.push<ListKeyDto>('/lists/new');
    if (key == null || !mounted) return;
    scope.views.refresh();
    setState(() => _selected = key);
  }

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    return ListenableBuilder(
      listenable: scope.views,
      builder: (context, _) {
        final lists = _lists = scope.views.lists;
        _ensureController(lists);
        final c = _controller!;
        final s = Theme.of(context).colorScheme;
        return Scaffold(
          body: SafeArea(
            bottom: false,
            child: Column(
              children: [
                SizedBox(
                  height: 64,
                  child: Stack(
                    alignment: Alignment.center,
                    children: [
                      Semantics(
                        header: true,
                        child: const Text(
                          'Tasks',
                          style: TextStyle(
                            fontSize: 24,
                            fontWeight: FontWeight.w500,
                          ),
                        ),
                      ),
                      Align(
                        alignment: AlignmentDirectional.centerEnd,
                        child: Padding(
                          padding: const EdgeInsets.only(right: 16),
                          child: IconButton.filledTonal(
                            tooltip: 'Settings',
                            onPressed: () => context.push('/settings'),
                            icon: const Icon(Icons.settings_outlined),
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
                const SyncIndicator(),
                TabBar(
                  controller: c,
                  isScrollable: true,
                  tabs: [
                    const Tab(
                      height: 48,
                      child: Icon(Icons.star, semanticLabel: 'Starred'),
                    ),
                    for (var i = 0; i < lists.length; i++)
                      _ListTab(lists[i], selected: c.index == i + 1),
                    const Tab(
                      height: 48,
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(Icons.add, size: 20),
                          SizedBox(width: 8),
                          Text('New list'),
                        ],
                      ),
                    ),
                  ],
                ),
                Expanded(
                  child: TabBarView(
                    controller: c,
                    children: [
                      const StarredPage(),
                      for (final l in lists)
                        ListPage(l.key, key: ValueKey(l.key)),
                      const SizedBox.shrink(),
                    ],
                  ),
                ),
              ],
            ),
          ),
          floatingActionButton: FloatingActionButton.large(
            tooltip: 'Create new task',
            backgroundColor: s.primaryContainer,
            foregroundColor: s.onPrimaryContainer,
            onPressed: scope.actions.onNewTask,
            child: const Icon(Icons.add, size: 36),
          ),
        );
      },
    );
  }
}

class _ListTab extends StatelessWidget {
  const _ListTab(this.list, {required this.selected});

  final ListSummaryDto list;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    return Tab(
      height: 48,
      child: Semantics(
        label: '${list.name}, ${list.openCount} active tasks',
        excludeSemantics: true,
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 180),
              child: Text(
                list.name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            if (!selected && list.openCount > 0) ...[
              const SizedBox(width: 8),
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                decoration: BoxDecoration(
                  color: s.surfaceContainerHighest,
                  borderRadius: BorderRadius.circular(12),
                ),
                child: Text(
                  '${list.openCount}',
                  style: TextStyle(fontSize: 13, color: s.onSurface),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
