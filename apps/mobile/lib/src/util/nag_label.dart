import '../rust/api/types.dart';

/// The intervals (minutes) "Keep reminding" offers. Another one, set with the
/// CLI or Taskwarrior, is kept and shown.
const nagChoices = [5, 15, 30, 60];

/// "Every 15 min", "Every hour", "Every 2 hours".
String nagLabel(int minutes) {
  if (minutes == 60) return 'Every hour';
  if (minutes % 60 == 0) return 'Every ${minutes ~/ 60} hours';
  return 'Every $minutes min';
}

/// The change from [before] to [after] (null: off).
PatchNag patchNag(int? before, int? after) => after == before
    ? const PatchNag.keep()
    : after == null
    ? const PatchNag.clear()
    : PatchNag.set_(after);
