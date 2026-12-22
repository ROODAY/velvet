import 'package:flutter/services.dart';

import '../rust/api/types.dart';

/// A tag's name while it is typed: a # in front is dropped, and spaces become
/// "-" once something follows them. One at the end stays a space, for
/// [String.trimRight] to drop. The core checks the rest (`checkTag`).
String typedTag(String text) => text
    .replaceFirst(RegExp(r'^[\s#]+'), '')
    .replaceAll(RegExp(r'-?\s+(?=\S)'), '-');

/// [typedTag] on a field.
final tagFormatter = TextInputFormatter.withFunction((_, value) {
  final text = typedTag(value.text);
  if (text == value.text) return value;
  // The cursor stays as far from the end.
  final at = value.selection.extentOffset;
  final after = at < 0 ? 0 : value.text.length - at;
  return TextEditingValue(
    text: text,
    selection: TextSelection.collapsed(
      offset: (text.length - after).clamp(0, text.length),
    ),
  );
});

/// What the question before deleting [t] says. The list shows only the open
/// tasks, so it names the completed ones.
String deleteText(TagSummaryDto t) {
  final done = t.totalCount - t.openCount;
  final stay = t.totalCount == 1 ? 'The task stays.' : 'The tasks stay.';
  if (done == 0) return stay;
  final which = t.totalCount == 1
      ? 'It is'
      : done == t.totalCount
      ? 'All of them are'
      : done == 1
      ? '1 of them is'
      : '$done of them are';
  return '$which completed. $stay';
}

/// Alphabetical, whatever the case, as the core orders a task's tags.
List<String> sortTags(Iterable<String> tags) =>
    tags.toSet().toList()..sort((a, b) {
      final byName = a.toLowerCase().compareTo(b.toLowerCase());
      return byName != 0 ? byName : a.compareTo(b);
    });

/// What the picker lists for the [text] typed: with none, the tags on open
/// tasks and the task's [own]; else every tag with the text in its name, the
/// same name first (then one that differs only in case), then those that start
/// with it.
List<String> pickerTags(
  List<TagSummaryDto> all,
  Iterable<String> own,
  String text,
) {
  if (text.isEmpty) {
    return sortTags([
      for (final t in all)
        if (t.openCount > 0) t.name,
      ...own,
    ]);
  }
  final lower = text.toLowerCase();
  int rank(String name) => name == text
      ? 0
      : name.toLowerCase() == lower
      ? 1
      : name.toLowerCase().startsWith(lower)
      ? 2
      : 3;
  final found = [
    for (final name in sortTags([for (final t in all) t.name, ...own]))
      if (name.toLowerCase().contains(lower)) name,
  ];
  return [
    for (var r = 0; r < 4; r++) ...found.where((name) => rank(name) == r),
  ];
}
