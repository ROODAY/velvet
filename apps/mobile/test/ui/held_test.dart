import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/rust/api/types.dart';
import 'package:velvet/src/ui/home/held.dart';

import '../support/pump_app.dart' show item;

TaskNodeDto _node(String id, [List<String> subs = const [], HeadingDto? h]) =>
    TaskNodeDto(
      task: item(id),
      subtasks: [for (final s in subs) item(s)],
      openSubtasks: subs.length,
      hasSubtasks: subs.isNotEmpty,
      heading: h,
    );
List<TaskNodeDto> _nodes(List<String> ids) => [for (final id in ids) _node(id)];

Map<String, Held> _held(Map<String, String?> entries) => {
  for (final e in entries.entries)
    e.key: Held(item(e.key), DateTime(2026), e.value),
};

/// Each row as "id" (open) or "id✓" (a held copy), subtasks in brackets.
List<String> _shape(List<TaskNodeDto> ns) => [
  for (final n in ns)
    (n.task.completed ? '${n.task.id}✓' : n.task.id) +
        (n.subtasks.isEmpty
            ? ''
            : '[${n.subtasks.map((s) => s.completed ? '${s.id}✓' : s.id).join(',')}]'),
];

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('withHeld', () {
    test('returns next itself when nothing is held', () {
      final next = _nodes(['a', 'c']);
      expect(withHeld(_nodes(['a', 'b', 'c']), next, const {}), same(next));
    });

    test('puts a held task back at its old place, marked completed', () {
      expect(
        _shape(
          withHeld(
            _nodes(['a', 'b', 'c']),
            _nodes(['a', 'c']),
            _held({'b': null}),
          ),
        ),
        ['a', 'b✓', 'c'],
      );
    });

    test('puts a held task that was last back at the end', () {
      expect(
        _shape(
          withHeld(
            _nodes(['a', 'b', 'c']),
            _nodes(['a', 'b']),
            _held({'c': null}),
          ),
        ),
        ['a', 'b', 'c✓'],
      );
    });

    test('puts a held task first when nothing before it remains', () {
      expect(
        _shape(
          withHeld(_nodes(['a', 'b', 'c']), _nodes(['c']), _held({'b': null})),
        ),
        ['b✓', 'c'],
      );
    });

    test('adds no copy once the task is back in next (undo)', () {
      final next = _nodes(['a', 'b', 'c']);
      expect(
        withHeld(_nodes(['a', 'b', 'c']), next, _held({'b': null})),
        same(next),
      );
    });

    test("hides a held task's successor, and shows it once released", () {
      final prev = _nodes(['a', 'b', 'c']);
      final next = _nodes(['a', 'c', 'b2']);
      final during = withHeld(prev, next, _held({'b': 'b2'}));
      expect(_shape(during), ['a', 'b✓', 'c']);
      expect(withHeld(during, next, const {}), same(next));
    });

    test('hides a successor that is a subtask', () {
      final prev = [
        _node('p', ['x']),
      ];
      final next = [
        _node('p', ['x2']),
      ];
      expect(_shape(withHeld(prev, next, _held({'x': 'x2'}))), ['p[x✓]']);
    });

    test('puts a held subtask back under its parent', () {
      final prev = [
        _node('p', ['x', 'y', 'z']),
        _node('q'),
      ];
      expect(
        _shape(
          withHeld(prev, [
            _node('p', ['x', 'z']),
            _node('q'),
          ], _held({'y': null})),
        ),
        ['p[x,y✓,z]', 'q'],
      );
    });

    test('brings a held task back with the subtasks it had', () {
      final prev = [
        _node('a'),
        _node('p', ['x', 'y']),
        _node('q'),
      ];
      expect(_shape(withHeld(prev, _nodes(['a', 'q']), _held({'p': null}))), [
        'a',
        'p✓[x✓,y✓]',
        'q',
      ]);
    });

    test('keeps two adjacent held tasks in their order', () {
      expect(
        _shape(
          withHeld(
            _nodes(['a', 'b', 'c', 'd']),
            _nodes(['a', 'd']),
            _held({'c': null, 'b': null}),
          ),
        ),
        ['a', 'b✓', 'c✓', 'd'],
      );
    });

    test(
      "keeps a copy's object between merges, so its row isn't drawn again",
      () {
        final h = _held({'b': null});
        final first = withHeld(_nodes(['a', 'b', 'c']), _nodes(['a', 'c']), h);
        final second = withHeld(first, _nodes(['z', 'a', 'c']), h);
        expect(_shape(second), ['z', 'a', 'b✓', 'c']);
        expect(second[2], same(first[1]));
      },
    );

    test('ignores held tasks this list never showed', () {
      final next = _nodes(['a']);
      expect(
        withHeld(_nodes(['a']), next, _held({'elsewhere': null})),
        same(next),
      );
    });

    test('keeps the heading above the copy, without a second one below it', () {
      final prev = [
        _node('a', const [], const HeadingDto.today()),
        _node('b'),
        _node('c', const [], const HeadingDto.tomorrow()),
      ];
      final next = [
        _node('b', const [], const HeadingDto.today()),
        _node('c', const [], const HeadingDto.tomorrow()),
      ];
      final out = withHeld(prev, next, _held({'a': null}));
      expect(_shape(out), ['a✓', 'b', 'c']);
      expect(
        [for (final n in out) n.heading],
        [const HeadingDto.today(), null, const HeadingDto.tomorrow()],
      );
    });

    test('rapid completes in one date group keep one heading', () {
      List<HeadingDto?> headings(List<TaskNodeDto> ns) => [
        for (final n in ns) n.heading,
      ];
      const today = HeadingDto.today();
      final prev = [
        _node('a', const [], today),
        ..._nodes(['b', 'c', 'd']),
      ];
      // a completed: its copy keeps the heading.
      final afterA = withHeld(prev, [
        _node('b', const [], today),
        ..._nodes(['c', 'd']),
      ], _held({'a': null}));
      expect(_shape(afterA), ['a✓', 'b', 'c', 'd']);
      expect(headings(afterA), [today, null, null, null]);
      // b completed within the 500 ms: one heading, above a's copy.
      final next = [_node('c', const [], today), _node('d')];
      final afterB = withHeld(afterA, next, _held({'a': null, 'b': null}));
      expect(_shape(afterB), ['a✓', 'b✓', 'c', 'd']);
      expect(headings(afterB), [today, null, null, null]);
      // a released: the heading stays above b's copy.
      final released = withHeld(afterB, next, _held({'b': null}));
      expect(_shape(released), ['b✓', 'c', 'd']);
      expect(headings(released), [today, null, null]);
    });
  });

  group('HeldController', () {
    test(
      'a hold at the click touches no list while the task is still in it',
      () {
        fakeAsync((async) {
          final c = HeldController();
          final rows = HeldRows(c)..update(_nodes(['a', 'b']));
          c.hold(item('b'), null);
          expect(rows.touched, isFalse);
          // Once the list no longer has it, it draws a copy.
          expect(_shape(rows.update(_nodes(['a']))), ['a', 'b✓']);
          expect(rows.copies, {'b'});
          c.dispose();
        });
      },
    );

    test('a hold elsewhere does not touch a list', () {
      fakeAsync((async) {
        final c = HeldController();
        final rows = HeldRows(c)..update(_nodes(['a', 'b']));
        c.hold(item('b'), null);
        rows.update(_nodes(['a']));
        c.hold(item('elsewhere'), null);
        expect(rows.touched, isFalse);
        c.dispose();
      });
    });

    test('releases each hold 500 ms after its click', () {
      fakeAsync((async) {
        final c = HeldController();
        final rows = HeldRows(c)..update(_nodes(['a', 'b']));
        c.hold(item('b'), null);
        rows.update(_nodes(['a']));
        async.elapse(const Duration(milliseconds: 250));
        c.hold(item('a'), null);
        async.elapse(const Duration(milliseconds: 249));
        expect(c.held.keys, containsAll(['a', 'b']));
        expect(rows.touched, isFalse);
        async.elapse(const Duration(milliseconds: 1));
        expect(c.held.keys, ['a']);
        expect(rows.touched, isTrue);
        expect(_shape(rows.update(_nodes(['a']))), ['a']);
        async.elapse(const Duration(milliseconds: 250));
        expect(c.held, isEmpty);
        c.dispose();
      });
    });

    test('a successor joins the hold running and keeps its end', () {
      fakeAsync((async) {
        final c = HeldController();
        final rows = HeldRows(c)..update(_nodes(['a', 'b']));
        c.hold(item('b'), null);
        async.elapse(const Duration(milliseconds: 100));
        c.hold(item('b'), 'b2');
        expect(_shape(rows.update(_nodes(['a', 'b2']))), ['a', 'b✓']);
        async.elapse(const Duration(milliseconds: 400));
        expect(rows.touched, isTrue);
        expect(_shape(rows.update(_nodes(['a', 'b2']))), ['a', 'b2']);
        c.dispose();
      });
    });

    testWidgets('ends the hold once an undone task is back, so a later delete '
        'brings no checked copy back', (tester) async {
      final c = HeldController();
      addTearDown(c.dispose);
      final rows = HeldRows(c)..update(_nodes(['a', 'b', 'c']));
      c.hold(item('b'), null);
      // Completed: the list draws the copy.
      expect(_shape(rows.update(_nodes(['a', 'c']))), ['a', 'b✓', 'c']);
      // Undo: b is back, and its hold ends after the frame.
      final back = _nodes(['a', 'b', 'c']);
      expect(rows.update(back), same(back));
      await tester.pump();
      expect(c.held, isEmpty);
      // Deleted within what was left of the 500 ms: no copy.
      final next = _nodes(['a', 'c']);
      expect(rows.update(next), same(next));
    });
  });
}
