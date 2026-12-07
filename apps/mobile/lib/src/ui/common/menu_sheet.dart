import 'package:flutter/material.dart';

/// Google Tasks' choice sheet: a small grey [header], then one row per
/// option with a 48dp leading slot that holds a check only on the selected
/// one. Pops the tapped option's value.
Future<T?> showMenuSheet<T>(
  BuildContext context, {
  required String header,
  required List<(T, String)> options,
  required T? selected,
}) {
  return showModalBottomSheet<T>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (context) {
      final s = Theme.of(context).colorScheme;
      return SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
              child: Text(
                header,
                style: TextStyle(fontSize: 14, color: s.onSurfaceVariant),
              ),
            ),
            Flexible(
              child: ListView(
                shrinkWrap: true,
                children: [
                  for (final (value, label) in options)
                    Semantics(
                      button: true,
                      selected: value == selected,
                      child: InkWell(
                        onTap: () => Navigator.of(context).pop(value),
                        child: ConstrainedBox(
                          constraints: const BoxConstraints(minHeight: 48),
                          child: Row(
                            children: [
                              SizedBox(
                                width: 48,
                                child: value == selected
                                    ? Icon(Icons.check, color: s.onSurface)
                                    : null,
                              ),
                              Expanded(
                                child: Text(
                                  label,
                                  style: const TextStyle(fontSize: 16),
                                ),
                              ),
                              const SizedBox(width: 16),
                            ],
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      );
    },
  );
}
