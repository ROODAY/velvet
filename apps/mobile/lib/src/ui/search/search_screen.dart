import 'dart:async';

import 'package:flutter/foundation.dart' show setEquals;
import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../state/views.dart';
import '../../util/priorities.dart';
import '../../util/tags.dart';
import '../common/menu_sheet.dart';
import '../home/held.dart';
import '../home/task_row.dart';
import '../scope.dart';
import '../theme.dart';

/// How long typing must pause before the results follow.
const searchDebounce = Duration(milliseconds: 150);

const _statusLabels = <(SearchStatusDto, String)>[
  (SearchStatusDto.open, 'Open'),
  (SearchStatusDto.completed, 'Completed'),
  (SearchStatusDto.both, 'Both'),
];

const _fieldLabels = <(SearchInDto, String)>[
  (SearchInDto.title, 'Title'),
  (SearchInDto.titleAndDetails, 'Title and details'),
];

String _labelOf<T>(List<(T, String)> labels, T value) =>
    labels.firstWhere((l) => l.$1 == value).$2;

/// [next] with the open matches of [prev] whose task is [held] and missing
/// from [next]'s open matches put back where they were (their group too if
/// it went, and not also among the completed); the successors of held tasks
/// hidden.
SearchResultDto? _withHeld(
  SearchResultDto? prev,
  SearchResultDto? next,
  Map<String, Held> held,
) {
  if (prev == null || next == null || held.isEmpty) return next;
  final open = {
    for (final g in next.groups)
      for (final h in g.open) h.task.id,
  };
  bool kept(SearchHitDto h) =>
      held.containsKey(h.task.id) && !open.contains(h.task.id);
  final successors = successorsOf(held);
  if (!prev.groups.any((g) => g.open.any(kept)) &&
      !successors.any(open.contains)) {
    return next;
  }
  final copies = {
    for (final g in prev.groups)
      for (final h in g.open)
        if (kept(h)) h.task.id,
  };
  final before = {for (final g in prev.groups) g.list.key: g};
  final now = {for (final g in next.groups) g.list.key: g};
  final groups = <SearchGroupDto>[];
  for (final g in keepInPlace(
    prev.groups,
    next.groups,
    (g) => g.list.key,
    (g) => g.open.any(kept),
  )) {
    final n = now[g.list.key];
    final hits = [
      for (final h in keepInPlace(
        before[g.list.key]?.open ?? const <SearchHitDto>[],
        n?.open ?? const <SearchHitDto>[],
        (h) => h.task.id,
        kept,
      ))
        if (!successors.contains(h.task.id)) h,
    ];
    final completed = [
      for (final h in n?.completed ?? const <SearchHitDto>[])
        if (!copies.contains(h.task.id)) h,
    ];
    if (hits.isEmpty && completed.isEmpty) continue;
    groups.add(
      SearchGroupDto(
        list: (n ?? g).list,
        count: (n ?? g).count,
        open: hits,
        completed: completed,
      ),
    );
  }
  return SearchResultDto(
    groups: groups,
    moreInCompleted: next.moreInCompleted,
    moreInDetails: next.moreInDetails,
  );
}

/// Full-screen search: the field at the top, the filters as chips under it,
/// the matches grouped by list. The core searches; this screen only asks.
/// Filters live in the screen, so they reset when it closes.
class SearchScreen extends StatefulWidget {
  const SearchScreen({super.key, this.tag});

  /// The tag it opens filtered by.
  final String? tag;

  @override
  State<SearchScreen> createState() => _SearchScreenState();
}

class _SearchScreenState extends State<SearchScreen> {
  final _field = TextEditingController();
  final _focus = FocusNode();
  Timer? _debounce;

  /// The text searched for: the field's, once typing pauses.
  String _text = '';
  SearchStatusDto _status = SearchStatusDto.open;
  SearchInDto _fields = SearchInDto.title;

  /// The lists searched; null is every list.
  Set<ListKeyDto>? _lists;

  /// The priorities searched, null among them for none; null is any.
  Set<String?>? _priorities;

  /// The tags searched; null is any.
  late Set<String>? _tags = widget.tag == null ? null : {widget.tag!};

  /// The tags filtered by before the last rename or delete of a tag here, and
  /// after it: an Undo goes back.
  (Set<String>?, Set<String>?)? _tagsBefore;
  StreamSubscription<TagChange>? _tagSub;

  /// The core's answer, and what is drawn: it with the held rows.
  SearchResultDto? _found;
  SearchResultDto? _result;

  /// The ids of the held tasks drawn.
  Set<String> _copies = const {};
  ViewsController? _views;
  HeldController? _held;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Covered (the editor, a sheet), the field can't take focus, so coming
    // back doesn't focus it again and open the keyboard. Only opening search
    // does (autofocus).
    _focus.canRequestFocus = ModalRoute.of(context)?.isCurrent ?? true;
    final scope = VelvetScope.of(context);
    // Rows completed here stay a moment, as in a list.
    if (!identical(scope.held, _held)) {
      _held?.removeListener(_heldChanged);
      _held = scope.held..addListener(_heldChanged);
    }
    // Results follow every change (a completed task, a sync).
    final views = scope.views;
    if (identical(views, _views)) return;
    _views?.removeListener(_run);
    _tagSub?.cancel();
    _views = views..addListener(_run);
    _tagSub = views.tagChanges.listen(_tagChanged);
    _search();
    _merge();
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _views?.removeListener(_run);
    _tagSub?.cancel();
    _held?.removeListener(_heldChanged);
    _field.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _typed(String value) {
    // The clear button follows the field at once.
    setState(() {});
    _debounce?.cancel();
    _debounce = Timer(searchDebounce, () {
      _text = value;
      _run();
    });
  }

  void _clear() {
    _debounce?.cancel();
    _field.clear();
    _text = '';
    _run();
  }

  /// The filter follows a tag renamed or deleted here, and the Undo.
  void _tagChanged(TagChange change) {
    final chosen = _tags;
    if (change.undone) {
      if (_tagsBefore case (
        final before,
        final after,
      ) when setEquals(chosen, after)) {
        _tags = before;
        return _run();
      }
    }
    final next = {
      for (final t in chosen ?? const <String>{}) ?change.follow(t),
    };
    _tags = next.isEmpty ? null : next;
    _tagsBefore = change.undone ? null : (chosen, _tags);
    _run();
  }

  void _run() {
    if (!mounted) return;
    _search();
    setState(_merge);
  }

  void _search() {
    final scope = VelvetScope.of(context);
    // A chosen list renamed or deleted meanwhile is no longer chosen; none
    // left, or every list, is all lists (as in the sheet).
    if (_lists case final chosen?) {
      final keys = {for (final l in scope.views.lists) l.key};
      final kept = chosen.where(keys.contains).toSet();
      if (kept.isEmpty || kept.length == keys.length) {
        _lists = null;
      } else if (kept.length != chosen.length) {
        _lists = kept;
      }
    }
    final text = _text.trim();
    SearchResultDto? result;
    if (text.isNotEmpty || _priorities != null || _tags != null) {
      try {
        result = scope.engine.search(
          SearchQueryDto(
            text: text,
            status: _status,
            fields: _fields,
            lists: _lists?.toList(),
            priorities: _priorities?.toList(),
            tags: _tags?.toList(),
          ),
          scope.views.today,
        );
      } on VelvetException {
        result = null;
      }
    }
    _found = result;
  }

  void _heldChanged() {
    if (mounted) setState(_merge);
  }

  void _merge() {
    final found = _found;
    _result = _withHeld(_result, found, _held!.held);
    if (identical(_result, found) || found == null) {
      _copies = const {};
      return;
    }
    final open = {
      for (final g in found.groups)
        for (final h in g.open) h.task.id,
    };
    _copies = {
      for (final g in _result!.groups)
        for (final h in g.open)
          if (!open.contains(h.task.id)) h.task.id,
    };
  }

  void _filter(VoidCallback change) {
    change();
    _run();
  }

  Future<void> _pickStatus() async {
    final chosen = await showMenuSheet<SearchStatusDto>(
      context,
      header: 'Status',
      options: _statusLabels,
      selected: _status,
    );
    if (chosen != null) _filter(() => _status = chosen);
  }

  Future<void> _pickFields() async {
    final chosen = await showMenuSheet<SearchInDto>(
      context,
      header: 'Search in',
      options: _fieldLabels,
      selected: _fields,
    );
    if (chosen != null) _filter(() => _fields = chosen);
  }

  Future<void> _pickLists() async {
    final lists = VelvetScope.of(context).views.lists;
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (context) => _ChoicesSheet<ListKeyDto>(
        title: 'Lists',
        any: 'All lists',
        options: [for (final l in lists) (l.key, l.name)],
        everyIsAny: true,
        initial: _lists,
        onChanged: (chosen) => _filter(() => _lists = chosen),
      ),
    );
  }

  Future<void> _pickPriorities() async {
    // What is chosen is always there, to untick.
    final own = {
      ...VelvetScope.of(context).engine.ownPriorities(),
      for (final p in _priorities ?? const <String?>{})
        if (p != null && isOwnPriority(p)) p,
    };
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (context) => _ChoicesSheet<String?>(
        title: 'Priority',
        any: _anyPriority,
        options: [
          ...priorities.reversed,
          for (final p in own) (p, p),
          (null, priorityLabel(null)),
        ],
        initial: _priorities,
        onChanged: (chosen) => _filter(() => _priorities = chosen),
      ),
    );
  }

  Future<void> _pickTags() async {
    // Tags only on completed tasks are offered when those are searched.
    final tags = sortTags([
      for (final t in VelvetScope.of(context).engine.tags())
        if (_status != SearchStatusDto.open || t.openCount > 0) t.name,
      ...?_tags,
    ]);
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (context) => _ChoicesSheet<String>(
        title: 'Tags',
        any: _anyTag,
        options: [for (final t in tags) (t, '#$t')],
        semantics: _tagSemantics,
        initial: _tags,
        onChanged: (chosen) => _filter(() => _tags = chosen),
      ),
    );
  }

  String _prioritiesLabel() => switch (_priorities) {
    null => _anyPriority,
    final p when p.length == 1 => priorityLabel(p.single),
    final p => '${p.length} priorities',
  };

  String _tagsLabel() => switch (_tags) {
    null => _anyTag,
    final t when t.length == 1 => '#${t.single}',
    final t => '${t.length} tags',
  };

  String _listsLabel(List<ListSummaryDto> all) {
    final chosen = _lists;
    if (chosen == null) return 'All lists';
    if (chosen.length == 1) {
      for (final l in all) {
        if (l.key == chosen.first) return l.name;
      }
    }
    return '${chosen.length} lists';
  }

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final s = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(
        titleSpacing: 0,
        title: TextField(
          controller: _field,
          focusNode: _focus,
          // Opened with a tag, the results come first.
          autofocus: widget.tag == null,
          textInputAction: TextInputAction.search,
          onChanged: _typed,
          style: const TextStyle(fontSize: 18),
          decoration: const InputDecoration(
            hintText: 'Search tasks',
            border: InputBorder.none,
          ),
        ),
        actions: [
          if (_field.text.isNotEmpty)
            IconButton(
              tooltip: 'Clear search',
              onPressed: _clear,
              icon: const Icon(Icons.close),
            ),
        ],
      ),
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Wrapped, so a widened filter never pushes another off screen.
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 4),
            child: Wrap(
              spacing: 8,
              runSpacing: 4,
              children: [
                _MenuChip(
                  label: _labelOf(_statusLabels, _status),
                  tooltip: 'Status',
                  active: _status != SearchStatusDto.open,
                  onTap: _pickStatus,
                ),
                _MenuChip(
                  label: _labelOf(_fieldLabels, _fields),
                  tooltip: 'Search in',
                  active: _fields != SearchInDto.title,
                  onTap: _pickFields,
                ),
                _MenuChip(
                  label: _listsLabel(scope.views.lists),
                  tooltip: 'Lists',
                  active: _lists != null,
                  onTap: _pickLists,
                ),
                _MenuChip(
                  label: _prioritiesLabel(),
                  tooltip: 'Priority',
                  active: _priorities != null,
                  onTap: _pickPriorities,
                ),
                _MenuChip(
                  label: _tagsLabel(),
                  semanticsLabel: switch (_tags) {
                    final t? when t.length == 1 => _tagSemantics(t.single),
                    _ => null,
                  },
                  tooltip: 'Tags',
                  active: _tags != null,
                  onTap: _pickTags,
                ),
              ],
            ),
          ),
          Expanded(
            child: switch (_result) {
              // An empty field shows nothing, not every task, unless a
              // priority or tag is chosen.
              null => const SizedBox.shrink(),
              final r when r.groups.isEmpty => _NoMatch(
                result: r,
                onCompleted: () =>
                    _filter(() => _status = SearchStatusDto.both),
                onDetails: () =>
                    _filter(() => _fields = SearchInDto.titleAndDetails),
              ),
              final r => _Results(r.groups, color: cardColor(s), held: _copies),
            },
          ),
        ],
      ),
    );
  }
}

/// A filter: its current value, a menu behind it. [active] when it is not the
/// default, so a widened search shows.
class _MenuChip extends StatelessWidget {
  const _MenuChip({
    required this.label,
    this.semanticsLabel,
    required this.tooltip,
    required this.active,
    required this.onTap,
  });

  final String label;
  final String? semanticsLabel;
  final String tooltip;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: FilterChip(
        selected: active,
        showCheckmark: false,
        onSelected: (_) => onTap(),
        label: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Flexible(
              child: Text(
                label,
                semanticsLabel: semanticsLabel,
                overflow: TextOverflow.ellipsis,
              ),
            ),
            const SizedBox(width: 4),
            const Icon(Icons.arrow_drop_down, size: 18),
          ],
        ),
      ),
    );
  }
}

const _anyPriority = 'Any priority';
const _anyTag = 'Any tag';
String _tagSemantics(String tag) => 'Tag $tag';

/// [any] ("All lists") or any set of the [options]. Each tap applies at once.
class _ChoicesSheet<T> extends StatefulWidget {
  const _ChoicesSheet({
    super.key,
    required this.title,
    required this.any,
    required this.options,
    this.semantics,
    this.everyIsAny = false,
    required this.initial,
    required this.onChanged,
  });

  final String title;
  final String any;
  final List<(T, String)> options;

  /// How an option is read out, if not as its label.
  final String Function(T value)? semantics;

  /// Whether every option chosen is [any].
  final bool everyIsAny;
  final Set<T>? initial;
  final ValueChanged<Set<T>?> onChanged;

  @override
  State<_ChoicesSheet<T>> createState() => _ChoicesSheetState<T>();
}

class _ChoicesSheetState<T> extends State<_ChoicesSheet<T>> {
  late Set<T>? _chosen = widget.initial;

  void _set(Set<T>? chosen) {
    // None chosen is any.
    final all =
        chosen == null ||
        chosen.isEmpty ||
        widget.everyIsAny && widget.options.every((o) => chosen.contains(o.$1));
    setState(() => _chosen = all ? null : chosen);
    widget.onChanged(_chosen);
  }

  void _toggle(T key) {
    final next = {...?_chosen};
    if (!next.remove(key)) next.add(key);
    _set(next);
  }

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final chosen = _chosen;
    return SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
            child: Text(
              widget.title,
              style: TextStyle(fontSize: 14, color: s.onSurfaceVariant),
            ),
          ),
          Flexible(
            child: ListView(
              shrinkWrap: true,
              children: [
                CheckboxListTile(
                  controlAffinity: ListTileControlAffinity.leading,
                  title: Text(widget.any),
                  value: chosen == null,
                  onChanged: (_) => _set(null),
                ),
                for (final (value, label) in widget.options)
                  CheckboxListTile(
                    controlAffinity: ListTileControlAffinity.leading,
                    title: Text(
                      label,
                      semanticsLabel: widget.semantics?.call(value),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                    value: chosen != null && chosen.contains(value),
                    onChanged: (_) => _toggle(value),
                  ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// "No tasks match", with the filters that would find something.
class _NoMatch extends StatelessWidget {
  const _NoMatch({
    required this.result,
    required this.onCompleted,
    required this.onDetails,
  });

  final SearchResultDto result;
  final VoidCallback onCompleted;
  final VoidCallback onDetails;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    return Padding(
      padding: const EdgeInsets.fromLTRB(24, 32, 24, 24),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            'No tasks match',
            textAlign: TextAlign.center,
            style: TextStyle(fontSize: 16, color: s.onSurfaceVariant),
          ),
          const SizedBox(height: 8),
          if (result.moreInCompleted)
            TextButton(
              onPressed: onCompleted,
              child: const Text('Search completed tasks too'),
            ),
          if (result.moreInDetails)
            TextButton(
              onPressed: onDetails,
              child: const Text('Search details too'),
            ),
        ],
      ),
    );
  }
}

/// Each list's matches as a card: its name and count, the open matches in
/// the list's order, then the completed ones. Built as they scroll into view:
/// a filter alone can match every task.
class _Results extends StatelessWidget {
  const _Results(this.groups, {required this.color, required this.held});

  final List<SearchGroupDto> groups;

  /// The tasks just completed here, kept a moment (see [TaskRow.held]).
  final Set<String> held;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return CustomScrollView(
      slivers: [
        SliverPadding(
          // The list goes on behind the system's navigation bar.
          padding: EdgeInsets.fromLTRB(
            8,
            8,
            8,
            24 + MediaQuery.paddingOf(context).bottom,
          ),
          sliver: SliverMainAxisGroup(
            slivers: [for (final g in groups) _card(g)],
          ),
        ),
      ],
    );
  }

  Widget _card(SearchGroupDto group) {
    final hits = [...group.open, ...group.completed];
    // After the header.
    final index = {for (final (i, h) in hits.indexed) h.task.id: i + 1};
    return SliverPadding(
      key: ValueKey(group.list.key),
      padding: const EdgeInsets.only(bottom: 12),
      sliver: DecoratedSliver(
        decoration: BoxDecoration(
          color: color,
          borderRadius: BorderRadius.circular(28),
        ),
        sliver: SliverList.builder(
          itemCount: hits.length + 1,
          // A row keeps its state when it moves.
          findChildIndexCallback: (k) => k is ValueKey ? index[k.value] : null,
          itemBuilder: (context, i) {
            if (i == 0) return _GroupHeader(group);
            final h = hits[i - 1];
            // The last one ends the card: its ink keeps in the corners.
            final last = i == hits.length;
            return Material(
              key: ValueKey(h.task.id),
              type: MaterialType.transparency,
              borderRadius: last
                  ? const BorderRadius.vertical(bottom: Radius.circular(28))
                  : null,
              clipBehavior: last ? Clip.antiAlias : Clip.none,
              child: Padding(
                padding: EdgeInsets.only(bottom: last ? 12 : 0),
                child: TaskRow(
                  h.task,
                  parentTitle: h.parentTitle,
                  openSubtasks: h.openSubtasks,
                  held: held.contains(h.task.id),
                ),
              ),
            );
          },
        ),
      ),
    );
  }
}

class _GroupHeader extends StatelessWidget {
  const _GroupHeader(this.group);

  final SearchGroupDto group;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final count = group.count;
    return Semantics(
      header: true,
      label:
          '${group.list.name}, $count '
          '${count == 1 ? 'match' : 'matches'}',
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(24, 16, 24, 4),
        child: Row(
          children: [
            Expanded(
              child: Text(
                group.list.name,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  fontSize: 18,
                  fontWeight: FontWeight.bold,
                ),
              ),
            ),
            const SizedBox(width: 12),
            Text(
              '$count',
              style: TextStyle(fontSize: 14, color: s.onSurfaceVariant),
            ),
          ],
        ),
      ),
    );
  }
}
