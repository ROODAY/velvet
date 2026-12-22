import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/util/tags.dart';

TagSummaryDto _t(String name, [int open = 1]) =>
    TagSummaryDto(name: name, openCount: open, totalCount: open + 1);

void main() {
  test('typing drops a # and turns spaces into -', () {
    expect(typedTag('#errand'), 'errand');
    expect(typedTag(' # errand'), 'errand');
    expect(typedTag('two words'), 'two-words');
    expect(typedTag('two-  words'), 'two-words');
    // Not yet: a keyboard adds one after a word.
    expect(typedTag('errand '), 'errand ');
    expect(typedTag('errand-'), 'errand-');
  });

  test('the delete question says how many tasks are completed', () {
    String text(int open, int total) =>
        deleteText(TagSummaryDto(name: 'a', openCount: open, totalCount: total));
    expect(text(2, 12), '10 of them are completed. The tasks stay.');
    expect(text(2, 3), '1 of them is completed. The tasks stay.');
    expect(text(0, 3), 'All of them are completed. The tasks stay.');
    expect(text(0, 1), 'It is completed. The task stays.');
    expect(text(3, 3), 'The tasks stay.');
    expect(text(1, 1), 'The task stays.');
  });

  test('the cursor stays where it was typed', () {
    TextEditingValue type(String text, int at) => tagFormatter.formatEditUpdate(
      TextEditingValue.empty,
      TextEditingValue(
        text: text,
        selection: TextSelection.collapsed(offset: at),
      ),
    );
    final v = type('ab cd', 3);
    expect(v.text, 'ab-cd');
    expect(v.selection.extentOffset, 3);
    final hash = type('#ab', 1);
    expect(hash.text, 'ab');
    expect(hash.selection.extentOffset, 0);
  });

  test('the picker lists tags on open tasks, and all of them for a text', () {
    final all = [_t('home'), _t('Errand'), _t('errand'), _t('old', 0)];
    expect(pickerTags(all, ['mine'], ''), ['Errand', 'errand', 'home', 'mine']);
    expect(pickerTags(all, [], 'ol'), ['old']);
    // The same name first, then one that differs only in case.
    expect(pickerTags([...all, _t('an-errand')], [], 'errand'), [
      'errand',
      'Errand',
      'an-errand',
    ]);
    expect(pickerTags(all, [], 'ERRAND'), ['Errand', 'errand']);
  });
}
