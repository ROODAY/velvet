import 'package:flutter/material.dart';

/// Close to Google Tasks' periwinkle blue; used when the device offers no
/// dynamic (wallpaper) colours.
const seedColor = Color(0xFF4A5FB5);

/// Material 3 theme. [dynamic] is the device's scheme, when it has one.
ThemeData buildTheme(Brightness brightness, ColorScheme? dynamic) {
  final scheme = dynamic != null && dynamic.brightness == brightness
      ? _withSurfaceTones(dynamic)
      : ColorScheme.fromSeed(seedColor: seedColor, brightness: brightness);
  final dark = brightness == Brightness.dark;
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
      unselectedLabelColor: scheme.onSurface,
      labelStyle: const TextStyle(fontSize: 16, fontWeight: FontWeight.w500),
      unselectedLabelStyle: const TextStyle(
        fontSize: 16,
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

/// The rounded cards the list and the completed section sit in.
Color cardColor(ColorScheme s) => s.brightness == Brightness.dark
    ? s.surfaceContainerLowest
    : s.surfaceContainerLow;
