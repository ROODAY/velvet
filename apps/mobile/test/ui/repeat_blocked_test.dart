import 'package:flutter_test/flutter_test.dart';
import 'package:velvet/src/ui/task/repeat_blocked.dart';

void main() {
  String? blocked({
    bool isSubtask = false,
    bool hasSubtasks = false,
    String? deadline,
    bool repeating = false,
  }) => repeatBlocked(
    isSubtask: isSubtask,
    hasSubtasks: hasSubtasks,
    deadline: deadline,
    repeating: repeating,
  );

  test('a plain task can repeat', () => expect(blocked(), isNull));

  test('a subtask can\'t', () {
    expect(blocked(isSubtask: true), 'Subtasks can\'t repeat.');
  });

  test('a task with subtasks can\'t', () {
    expect(blocked(hasSubtasks: true), 'Tasks with subtasks can\'t repeat.');
  });

  test('a task with a deadline can\'t', () {
    expect(
      blocked(deadline: '2026-12-20'),
      'Remove the deadline to repeat this task.',
    );
  });

  test('the first match wins', () {
    expect(
      blocked(isSubtask: true, hasSubtasks: true, deadline: '2026-12-20'),
      'Subtasks can\'t repeat.',
    );
    expect(
      blocked(hasSubtasks: true, deadline: '2026-12-20'),
      'Tasks with subtasks can\'t repeat.',
    );
  });

  test('a task that already repeats is never blocked', () {
    expect(
      blocked(
        isSubtask: true,
        hasSubtasks: true,
        deadline: '2026-12-20',
        repeating: true,
      ),
      isNull,
    );
  });
}
