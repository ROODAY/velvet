// Port of apps/web/src/lib/dateLabels.ts. Everything takes the time zone
// explicitly, so results never depend on the machine's zone. Day arithmetic is
// done on civil dates, so DST changes cannot shift a label.
import 'package:timezone/timezone.dart' as tz;

import '../rust/api/types.dart';

const _weekdays = [
  'Sunday',
  'Monday',
  'Tuesday',
  'Wednesday',
  'Thursday',
  'Friday',
  'Saturday',
];
const _months = [
  'Jan',
  'Feb',
  'Mar',
  'Apr',
  'May',
  'Jun',
  'Jul',
  'Aug',
  'Sep',
  'Oct',
  'Nov',
  'Dec',
];

const _longMonths = [
  'January',
  'February',
  'March',
  'April',
  'May',
  'June',
  'July',
  'August',
  'September',
  'October',
  'November',
  'December',
];

/// "Dec 4, 2026".
String mediumDateLabel(int y, int m, int d) => '${_months[m - 1]} $d, $y';

/// "Friday, December 4, 2026", for screen readers.
String fullDateLabel(int y, int m, int d) =>
    '${_weekdays[_weekday(y, m, d)]}, ${_longMonths[m - 1]} $d, $y';

class _Civil {
  final int y, m, d;
  const _Civil(this.y, this.m, this.d);
}

/// Wall-clock parts of an instant.
class Zoned {
  final int y, m, d, h, min, s;
  const Zoned(this.y, this.m, this.d, this.h, this.min, this.s);
}

/// The wall-clock parts of the instant [ms] in [loc].
Zoned zonedParts(int ms, tz.Location loc) {
  final t = tz.TZDateTime.fromMillisecondsSinceEpoch(loc, ms);
  return Zoned(t.year, t.month, t.day, t.hour, t.minute, t.second);
}

final _ymdRe = RegExp(r'^(\d{4})-(\d{2})-(\d{2})$');

/// Parses YYYY-MM-DD; null when malformed or not a real date.
_Civil? _parseYmd(String s) {
  final m = _ymdRe.firstMatch(s);
  if (m == null) return null;
  final y = int.parse(m[1]!), mo = int.parse(m[2]!), d = int.parse(m[3]!);
  final t = DateTime.utc(y, mo, d);
  return t.year == y && t.month == mo && t.day == d ? _Civil(y, mo, d) : null;
}

int _dayNumber(int y, int m, int d) =>
    DateTime.utc(y, m, d).millisecondsSinceEpoch ~/ 86400000;

// DateTime.weekday is 1 = Monday .. 7 = Sunday; the table is 0 = Sunday.
int _weekday(int y, int m, int d) => DateTime.utc(y, m, d).weekday % 7;

String _ymd(int y, int m, int d) =>
    '${y.toString().padLeft(4, '0')}-${m.toString().padLeft(2, '0')}-${d.toString().padLeft(2, '0')}';

/// Today's date in [loc] as YYYY-MM-DD.
String todayYmd(DateTime now, tz.Location loc) {
  final c = zonedParts(now.millisecondsSinceEpoch, loc);
  return _ymd(c.y, c.m, c.d);
}

/// The date [days] after [ymdStr] (negative for before) as YYYY-MM-DD.
String addDays(String ymdStr, int days) {
  final c = _parseYmd(ymdStr) ?? const _Civil(1970, 1, 1);
  final t = DateTime.utc(c.y, c.m, c.d + days);
  return _ymd(t.year, t.month, t.day);
}

String _shortDate(int y, int m, int d) =>
    '${_weekdays[_weekday(y, m, d)].substring(0, 3)}, ${_months[m - 1]} $d';

String _dayLabel(int y, int m, int d, DateTime now, tz.Location loc) {
  final today = zonedParts(now.millisecondsSinceEpoch, loc);
  final diff = _dayNumber(y, m, d) - _dayNumber(today.y, today.m, today.d);
  if (diff == 0) return 'Today';
  if (diff == 1) return 'Tomorrow';
  if (diff == -1) return 'Yesterday';
  if (diff >= 2 && diff <= 6) return _weekdays[_weekday(y, m, d)];
  if (y == today.y) return _shortDate(y, m, d);
  return '${_months[m - 1]} $d, $y';
}

/// A group's heading: "Past", "Today", "Tomorrow", "Sat, Dec 19" (with the year
/// when it is not [todayYmdStr]'s), "No date", "No deadline", or a priority. The
/// same texts as the core's `heading_label`.
String headingLabel(HeadingDto h, String todayYmdStr) {
  switch (h) {
    case HeadingDto_Past():
      return 'Past';
    case HeadingDto_Today():
      return 'Today';
    case HeadingDto_Tomorrow():
      return 'Tomorrow';
    case HeadingDto_NoDate():
      return 'No date';
    case HeadingDto_NoDeadline():
      return 'No deadline';
    case HeadingDto_Priority(:final field0):
      return switch (field0) {
        null => 'No priority',
        'H' => 'High',
        'M' => 'Medium',
        'L' => 'Low',
        final own => own,
      };
    case HeadingDto_On(:final field0):
      final c = _parseYmd(field0);
      if (c == null) return '';
      final today = _parseYmd(todayYmdStr);
      return today != null && c.y == today.y
          ? _shortDate(c.y, c.m, c.d)
          : '${_shortDate(c.y, c.m, c.d)}, ${c.y}';
  }
}

String _clock(int h, int min) =>
    '${h % 12 == 0 ? 12 : h % 12}:${min.toString().padLeft(2, '0')} ${h < 12 ? 'AM' : 'PM'}';

/// "" when the value is malformed, so a bad task still renders (without its chip).
String whenLabel(WhenDto w, DateTime now, tz.Location loc) {
  switch (w) {
    case WhenDto_AllDay(:final field0):
      final c = _parseYmd(field0);
      return c == null ? '' : _dayLabel(c.y, c.m, c.d, now, loc);
    case WhenDto_At(:final field0):
      final t = zonedParts(field0, loc);
      return '${_dayLabel(t.y, t.m, t.d, now, loc)}, ${_clock(t.h, t.min)}';
  }
}

/// The time of the instant [ms] in [loc]: "2:18 PM".
String timeLabel(int ms, tz.Location loc) {
  final t = zonedParts(ms, loc);
  return _clock(t.h, t.min);
}

String deadlineLabel(String d, DateTime now, tz.Location loc) {
  final c = _parseYmd(d);
  if (c == null) return '';
  final label = _dayLabel(c.y, c.m, c.d, now, loc);
  const relative = ['Today', 'Tomorrow', 'Yesterday'];
  return 'Due ${relative.contains(label) ? label.toLowerCase() : label}';
}

String completedLabel(int ms, tz.Location loc) {
  final c = zonedParts(ms, loc);
  return 'Completed: ${_shortDate(c.y, c.m, c.d)}';
}

String nextLabel(WhenDto w, DateTime now, tz.Location loc) {
  final l = whenLabel(w, now, loc);
  return l.isEmpty ? '' : 'Next: $l';
}

/// "just now", "5 min ago", "2 hr ago", else the date ("Dec 2", or
/// "Dec 30, 2025" in another year).
String relativeTime(int ms, int nowMs, tz.Location loc) {
  final age = nowMs - ms;
  if (age < 60000) return 'just now';
  if (age < 3600000) return '${age ~/ 60000} min ago';
  if (age < 86400000) return '${age ~/ 3600000} hr ago';
  final c = zonedParts(ms, loc);
  final label = '${_months[c.m - 1]} ${c.d}';
  return c.y == zonedParts(nowMs, loc).y ? label : '$label, ${c.y}';
}

/// The date of the instant [ms] in [loc]: "Jan 31, 2027" (the web's
/// `fullDate`).
String fullDate(int ms, tz.Location loc) {
  final c = zonedParts(ms, loc);
  return mediumDateLabel(c.y, c.m, c.d);
}

/// The date and time of the instant [ms] in [loc]: "Jan 31, 2027, 12:00 AM"
/// (the web's `fullDateTime`).
String fullDateTime(int ms, tz.Location loc) {
  final c = zonedParts(ms, loc);
  return '${mediumDateLabel(c.y, c.m, c.d)}, ${_clock(c.h, c.min)}';
}
