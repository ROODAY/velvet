import 'package:flutter/material.dart';

/// A key's 24 words, numbered, two to a row (12 rows on a phone), read left
/// to right as the web's grid. Holds a key: never log [words].
class WordsGrid extends StatelessWidget {
  const WordsGrid({super.key, required this.words});

  /// The words, separated by spaces.
  final String words;

  static const _columns = 2;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final list = words.split(' ').where((w) => w.isNotEmpty).toList();
    final style = Theme.of(context).textTheme.bodyLarge;
    final number = style?.copyWith(
      color: scheme.onSurfaceVariant,
      fontFeatures: const [FontFeature.tabularFigures()],
    );
    Widget cell(int i) => Row(
      children: [
        SizedBox(
          width: 36,
          child: Text('${i + 1}.', textAlign: TextAlign.right, style: number),
        ),
        const SizedBox(width: 8),
        Expanded(child: Text(list[i], style: style)),
      ],
    );
    final rows = (list.length + _columns - 1) ~/ _columns;
    return Semantics(
      label: 'Your 24 words',
      container: true,
      child: Container(
        padding: const EdgeInsets.symmetric(vertical: 12, horizontal: 8),
        decoration: BoxDecoration(
          border: Border.all(color: scheme.outlineVariant),
          borderRadius: BorderRadius.circular(8),
        ),
        child: Column(
          children: [
            for (var r = 0; r < rows; r++)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 2),
                child: Row(
                  children: [
                    for (var c = 0; c < _columns; c++)
                      Expanded(
                        child: r * _columns + c < list.length
                            ? cell(r * _columns + c)
                            : const SizedBox.shrink(),
                      ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}
