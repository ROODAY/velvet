import 'package:flutter/widgets.dart';

/// The app's motion timings and curve, in one place (the web's twin is
/// `src/lib/motion.ts`).
abstract final class Motion {
  /// Rows below a task that appeared slide down.
  static const appear = Duration(milliseconds: 300);

  /// Rows below a task that went slide up.
  static const disappear = Duration(milliseconds: 150);

  /// Rows that changed places slide to their new ones.
  static const reorder = Duration(milliseconds: 150);

  /// How long a row completed here stays, from the tap.
  static const hold = Duration(milliseconds: 500);

  /// The check filling the circle.
  static const check = Duration(milliseconds: 270);

  /// CSS `ease`.
  static const ease = Cubic(0.25, 0.1, 0.25, 1);
}

/// Whether the system asks for less motion (Settings, Accessibility, Remove
/// animations): then nothing slides and nothing waits.
bool reduceMotion(BuildContext c) => MediaQuery.disableAnimationsOf(c);
