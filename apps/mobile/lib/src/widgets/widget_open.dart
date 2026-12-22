import '../rust/api/types.dart';
import 'home_widgets.dart';

/// What a tap on a home screen widget opens in the app.
sealed class WidgetOpen {
  const WidgetOpen();

  /// From the link WidgetTapActivity.kt passes on; null when it isn't one.
  static WidgetOpen? parse(String? link) {
    final u = link == null ? null : Uri.tryParse(link);
    if (u == null || u.scheme != 'velvet') return null;
    final q = u.queryParameters;
    switch (u.host) {
      case 'task':
        final id = q['id'];
        return id == null ? null : OpenTask(id);
      case 'add':
        final list = q['list'];
        return OpenAdd(
          list: list == null || list == 'my'
              ? const ListKeyDto.myTasks()
              : list == starredWidgetId
              ? null
              : ListKeyDto.named(list.substring('n:'.length)),
          pickList: list == null,
          day: q['day'],
        );
    }
    return null;
  }
}

class OpenTask extends WidgetOpen {
  const OpenTask(this.id);
  final String id;
}

/// The add sheet. [list] is null for Starred; [day] fills in the date.
class OpenAdd extends WidgetOpen {
  const OpenAdd({required this.list, required this.pickList, this.day});
  final ListKeyDto? list;
  final bool pickList;
  final String? day;
}
