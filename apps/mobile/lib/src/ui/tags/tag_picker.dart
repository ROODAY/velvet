import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../util/tags.dart';
import '../error_text.dart';
import '../scope.dart';

/// A task's tags: a search box, and the tags to tick, several before closing.
/// What is typed can become a new tag. [ticked] are the task's; [own] stay
/// listed without a tick too. Both are read again when [changed] tells. Each
/// tick is told to [onChanged] at once.
/// Returns true when "Edit tags" was chosen.
Future<bool> showTagPicker(
  BuildContext context, {
  required Iterable<String> Function() ticked,
  required Iterable<String> Function() own,
  required Listenable changed,
  required void Function(String tag, bool on) onChanged,
}) async =>
    await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (_) => ListenableBuilder(
        listenable: changed,
        builder: (_, _) => _TagPicker(
          ticked: {...ticked()},
          own: {...own()},
          onChanged: onChanged,
        ),
      ),
    ) ??
    false;

class _TagPicker extends StatefulWidget {
  const _TagPicker({
    required this.ticked,
    required this.own,
    required this.onChanged,
  });

  final Set<String> ticked;
  final Set<String> own;
  final void Function(String tag, bool on) onChanged;

  @override
  State<_TagPicker> createState() => _TagPickerState();
}

class _TagPickerState extends State<_TagPicker> {
  final _field = TextEditingController();

  /// The tags to offer. One that breaks the rules (from Taskwarrior) can stay
  /// on its tasks, but the core doesn't add it to another.
  late final List<TagSummaryDto> _all = [
    for (final t in VelvetScope.of(context).engine.tags())
      if (_check(t.name).$1 == t.name) t,
  ];

  @override
  void dispose() {
    _field.dispose();
    super.dispose();
  }

  /// The name to store for [text], or why it can't be a tag.
  (String?, String?) _check(String text) {
    try {
      return (VelvetScope.of(context).engine.checkTag(text), null);
    } on VelvetException catch (e) {
      return (null, errorSentence(e));
    }
  }

  void _set(String tag, bool on) {
    setState(_field.clear); // The next one is typed from the start.
    widget.onChanged(tag, on);
  }

  /// Enter ticks the tag typed, or creates it. It never unticks one, nor takes
  /// one that only starts with the text.
  void _submit(List<String> tags, String name) {
    if (tags.contains(name)) return _set(name, true);
    final created = name.isEmpty ? null : _check(name).$1;
    if (created != null) _set(created, true);
  }

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final name = _field.text.trimRight();
    final tags = pickerTags(_all, widget.own, name);
    final isNew = name.isNotEmpty && !tags.contains(name);
    final refused = isNew ? _check(name).$2 : null;
    final edit = ListTile(
      leading: const Icon(Icons.edit_outlined),
      title: const Text('Edit tags'),
      onTap: () => Navigator.of(context).pop(true),
    );
    return Padding(
      padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
      // One height, so the sheet stays put while typing; all there is on a
      // short screen.
      child: SizedBox(
        height: math.max(MediaQuery.sizeOf(context).height * 0.6, 360),
        child: SafeArea(
          child: LayoutBuilder(
            builder: (context, box) {
              // Over the keyboard in landscape there is room for little more than
              // the field: "Edit tags" then scrolls with the tags.
              final tight =
                  box.maxHeight < MediaQuery.textScalerOf(context).scale(240);
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
                    child: TextField(
                      controller: _field,
                      autocorrect: false,
                      enableSuggestions: false,
                      inputFormatters: [tagFormatter],
                      textInputAction: TextInputAction.done,
                      onChanged: (_) => setState(() {}),
                      // Without this Enter would close the keyboard.
                      onEditingComplete: () {},
                      onSubmitted: (_) => _submit(tags, name),
                      decoration: const InputDecoration(
                        icon: Icon(Icons.search),
                        hintText: 'Search or create tags',
                        border: InputBorder.none,
                      ),
                    ),
                  ),
                  const Divider(height: 1),
                  Expanded(
                    child: ListView(
                      padding: EdgeInsets.zero,
                      children: [
                        for (final tag in tags)
                          CheckboxListTile(
                            key: ValueKey(tag),
                            controlAffinity: ListTileControlAffinity.leading,
                            title: Text('#$tag', semanticsLabel: 'Tag $tag'),
                            value: widget.ticked.contains(tag),
                            onChanged: (on) => _set(tag, on!),
                          ),
                        if (isNew && refused == null)
                          ListTile(
                            leading: const Icon(Icons.add),
                            title: Text('Create #$name'),
                            onTap: () => _submit(tags, name),
                          ),
                        if (refused != null || (name.isEmpty && tags.isEmpty))
                          Padding(
                            padding: const EdgeInsets.all(16),
                            child: Text(
                              refused ??
                                  'No tags yet. Type a name to create one.',
                              style: TextStyle(
                                fontSize: 14,
                                color: s.onSurfaceVariant,
                              ),
                            ),
                          ),
                        if (tight) ...[const Divider(height: 1), edit],
                      ],
                    ),
                  ),
                  if (!tight) ...[const Divider(height: 1), edit],
                ],
              );
            },
          ),
        ),
      ),
    );
  }
}
