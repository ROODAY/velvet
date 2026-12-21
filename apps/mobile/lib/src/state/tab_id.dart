import '../rust/api/types.dart';

/// The Agenda tab's id.
const agendaTabId = 'agenda';

/// The Starred tab's id.
const starredTabId = 'starred';

/// How a home tab is stored in the settings: `agenda`, `starred`, `my`, or
/// `list:` and the list's name. [list] is null for the Starred tab; the
/// Agenda's is [agendaTabId]. Ids, not positions, so a tab added before the
/// lists leaves saved values meaning what they did.
String tabIdOf(ListKeyDto? list) => switch (list) {
  null => starredTabId,
  ListKeyDto_MyTasks() => 'my',
  ListKeyDto_Named(:final field0) => 'list:$field0',
};
