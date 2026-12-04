import 'package:timezone/timezone.dart' as tz;

import '../rust/api/types.dart';
import 'date_labels.dart';

/// A task's date as a day and an optional wall-clock time. Dart only converts
/// between the form and the engine's [WhenDto]; the engine owns the meaning.
class WhenParts {
  const WhenParts(this.ymd, this.hour, this.minute);

  final String ymd;
  final int? hour;
  final int? minute;

  bool get hasTime => hour != null && minute != null;

  WhenParts withYmd(String y) => WhenParts(y, hour, minute);
  WhenParts withTime(int h, int m) => WhenParts(ymd, h, m);
  WhenParts withoutTime() => WhenParts(ymd, null, null);
}

/// The parts of [when] in [loc]; today with no time when there is none.
WhenParts whenToParts(WhenDto? when, DateTime now, tz.Location loc) {
  switch (when) {
    case WhenDto_AllDay(:final field0):
      return WhenParts(field0, null, null);
    case WhenDto_At(:final field0):
      final z = zonedParts(field0, loc);
      final ymd =
          '${z.y.toString().padLeft(4, '0')}-${z.m.toString().padLeft(2, '0')}-${z.d.toString().padLeft(2, '0')}';
      return WhenParts(ymd, z.h, z.min);
    case null:
      return WhenParts(todayYmd(now, loc), null, null);
  }
}

WhenDto partsToWhen(WhenParts p, tz.Location loc) {
  if (!p.hasTime) return WhenDto.allDay(p.ymd);
  final d = p.ymd.split('-').map(int.parse).toList();
  final t = tz.TZDateTime(loc, d[0], d[1], d[2], p.hour!, p.minute!);
  return WhenDto.at(t.millisecondsSinceEpoch);
}
