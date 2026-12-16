import '../rust/api/types.dart';

/// The Starred tab's id.
const starredTabId = 'starred';

/// How a home tab is stored in the settings: `starred`, `my`, or `list:` and
/// the list's name. [list] is null for the Starred tab.
String tabIdOf(ListKeyDto? list) => switch (list) {
  null => starredTabId,
  ListKeyDto_MyTasks() => 'my',
  ListKeyDto_Named(:final field0) => 'list:$field0',
};
