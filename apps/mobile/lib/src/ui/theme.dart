import 'package:flutter/material.dart';

import '../util/priorities.dart' show isOwnPriority;

/// Velvet's violet (docs/brand); used unless the person turned on dynamic
/// (wallpaper) colours in Settings. It is the accent in light; dark uses the app icon's
/// lavender, which is too faint on white.
const seedColor = Color(0xFF7C3AED);
const _darkAccent = Color(0xFFA78BFA);

/// Material 3 theme. [dynamic] is the device's scheme, when it is
/// wanted and the device has one.
ThemeData buildTheme(Brightness brightness, ColorScheme? dynamic) {
  final dark = brightness == Brightness.dark;
  final scheme = dynamic != null && dynamic.brightness == brightness
      ? _withSurfaceTones(dynamic)
      : ColorScheme.fromSeed(
          seedColor: seedColor,
          brightness: brightness,
          primary: dark ? _darkAccent : seedColor,
          onPrimary: dark ? const Color(0xFF22005D) : Colors.white,
        );
  return ThemeData(
    useMaterial3: true,
    colorScheme: scheme,
    // Page background a step off the cards, as in Google Tasks.
    scaffoldBackgroundColor: pageColor(scheme),
    appBarTheme: AppBarTheme(
      backgroundColor: pageColor(scheme),
      surfaceTintColor: Colors.transparent,
      scrolledUnderElevation: 0,
    ),
    tabBarTheme: TabBarThemeData(
      indicatorSize: TabBarIndicatorSize.label,
      indicator: UnderlineTabIndicator(
        borderSide: BorderSide(color: scheme.primary, width: 3),
        borderRadius: const BorderRadius.vertical(top: Radius.circular(3)),
      ),
      labelColor: scheme.primary,
      unselectedLabelColor: scheme.onSurfaceVariant,
      labelStyle: const TextStyle(fontSize: 14, fontWeight: FontWeight.w500),
      unselectedLabelStyle: const TextStyle(
        fontSize: 14,
        fontWeight: FontWeight.w500,
      ),
      dividerColor: scheme.outlineVariant.withValues(alpha: dark ? 0.4 : 0.6),
      tabAlignment: TabAlignment.start,
      overlayColor: WidgetStateProperty.all(Colors.transparent),
    ),
    snackBarTheme: const SnackBarThemeData(behavior: SnackBarBehavior.floating),
  );
}

/// The device's dynamic scheme can come without the surface-container tones,
/// which Flutter then fills with plain `surface`: cards would vanish into the
/// page. Take the tones from a scheme seeded with the same primary.
ColorScheme _withSurfaceTones(ColorScheme d) {
  final t = ColorScheme.fromSeed(
    seedColor: d.primary,
    brightness: d.brightness,
  );
  return d.copyWith(
    surfaceContainerLowest: t.surfaceContainerLowest,
    surfaceContainerLow: t.surfaceContainerLow,
    surfaceContainer: t.surfaceContainer,
    surfaceContainerHigh: t.surfaceContainerHigh,
    surfaceContainerHighest: t.surfaceContainerHighest,
  );
}

/// The page behind the cards.
Color pageColor(ColorScheme s) => s.surfaceContainer;

/// A priority's colour, the same with dynamic colours: orange, blue and teal,
/// as red is overdue and violet the accent. One of the user's own (see
/// [isOwnPriority]) is grey.
Color priorityColor(ColorScheme s, String priority) {
  final dark = s.brightness == Brightness.dark;
  return switch (priority) {
    'H' => dark ? const Color(0xFFFF9B6B) : const Color(0xFFB93A0B),
    'M' => dark ? const Color(0xFF7CB8FF) : const Color(0xFF0B62BD),
    'L' => dark ? const Color(0xFF5FD0C0) : const Color(0xFF0F706A),
    _ => s.onSurfaceVariant,
  };
}

/// The rounded cards the list and the completed section sit in.
Color cardColor(ColorScheme s) =>
    s.brightness == Brightness.dark ? s.surfaceContainerLowest : s.surface;
