import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/core/engine.dart';
import 'package:velvet/src/ui/error_text.dart';

void main() {
  test('invalid input is capitalised and ended with a full stop', () {
    expect(
      errorSentence(
        const VelvetException('invalid_input', 'a repeating task needs a date'),
      ),
      'A repeating task needs a date.',
    );
  });

  test('text already ending in ? or . is unchanged', () {
    expect(
      errorSentence(const VelvetException('invalid_input', 'Why not?')),
      'Why not?',
    );
    expect(
      errorSentence(const VelvetException('invalid_input', 'Done.')),
      'Done.',
    );
  });

  test('other errors keep their message as is', () {
    expect(
      errorSentence(const VelvetException('storage', 'disk full')),
      'disk full',
    );
  });
}
