// Settings → Account and devices → Encryption key: show, replace, and
// cancel a pending replacement. The port of the web's `KeyPanel.tsx`, copy
// included. The key and the words live only in this widget's state while
// shown: Hide, Done and leaving the screen (dispose) drop them.

import 'package:flutter/material.dart';

import '../../account/account_service.dart';
import '../../account/session_sync.dart' show AbortAdopted, AbortSettled;
import '../../account/signin.dart' show changesAdded;
import '../../state/sync_controller.dart';
import '../common/copy_secret.dart';
import '../common/note_box.dart';
import '../common/undo_snackbar.dart';
import '../scope.dart';
import 'password_prompt.dart';
import 'sign_in_flow.dart' show saveWordsText;
import 'words_grid.dart';

const rotationWarningText =
    'Replacing the encryption key protects future data only: anyone who '
    'synced with the old key keeps what they have. Your other devices are '
    'signed out, and each needs the new key to sign in again.';
const _replacingText =
    'Replacing the key… This can take a minute for a large account.';
const _unknownText =
    "Couldn't tell whether the key was replaced. Prio keeps the new key on "
    'this device and finishes when the server answers.';
const taskwarriorOffText =
    'Allow Taskwarrior was turned off. Turn it on again for the new settings.';

/// An adopted pending key, short (the web's `KEY_ADOPTED`).
const keyAdoptedText =
    'Your key replacement went through: this device now uses the new key.';
const _finishedText =
    '$keyAdoptedText Your other devices need its words to sign in again: '
    'Show encryption key to see them.';
const _earlierText =
    'An earlier key replacement from this device had gone through, so no new '
    'one was started. This is its key.';

/// A key replacement is pending (this device's or another's): sync waits
/// until it is cancelled (or finishes).
bool rotationPending(SyncStatus s) =>
    s == SyncStatus.rotationInProgress || s == SyncStatus.rotationUnfinished;

/// "Cancel the key replacement": the password, then
/// [AccountService.rotateAbort]. A replacement that had gone through is
/// adopted, and a snackbar says so (with the changes it added).
class CancelRotation extends StatelessWidget {
  const CancelRotation({super.key, this.onSettled});

  /// After the cancel (the account may have a new key).
  final VoidCallback? onSettled;

  Future<void> _cancel(BuildContext context) async {
    final scope = PrioScope.of(context);
    final messenger = ScaffoldMessenger.of(context);
    AbortSettled? out;
    final ok = await showPasswordPrompt(
      context,
      title: 'Cancel the key replacement?',
      message: 'The account keeps its current key, and sync goes on with it.',
      confirmLabel: 'Cancel the replacement',
      onSubmit: (password) async {
        out = await scope.accounts.rotateAbort(password);
      },
    );
    if (!ok) return;
    if (out case AbortAdopted(:final applied)) {
      showNote(
        messenger,
        applied > 0
            ? '$keyAdoptedText ${changesAdded(applied)}'
            : keyAdoptedText,
      );
    }
    onSettled?.call();
  }

  @override
  Widget build(BuildContext context) => Align(
    alignment: AlignmentDirectional.centerStart,
    child: OutlinedButton(
      onPressed: () => _cancel(context),
      child: const Text('Cancel the key replacement'),
    ),
  );
}

sealed class _Shown {
  const _Shown();
}

class _ShownKey extends _Shown {
  const _ShownKey(this.key);
  final ShownKey key;
}

class _Replaced extends _Shown {
  const _Replaced(this.done, {required this.taskwarrior});
  final RotateDone done;
  final bool taskwarrior;
}

/// The Encryption key section. [taskwarrior]: Allow Taskwarrior is on (a
/// replacement turns it off, and says so). [ready]: the account and `me` are
/// known; [confirmed]: the address is confirmed (the server refuses the
/// password check until it is). [onReplaced] runs after a replacement went
/// through, or this device's pending key settled (the account changed).
class KeyPanel extends StatefulWidget {
  const KeyPanel({
    super.key,
    required this.taskwarrior,
    required this.ready,
    required this.confirmed,
    required this.onReplaced,
  });

  final bool taskwarrior;
  final bool ready;
  final bool confirmed;
  final VoidCallback onReplaced;

  @override
  State<KeyPanel> createState() => _KeyPanelState();
}

class _KeyPanelState extends State<KeyPanel> {
  _Shown? _shown;
  bool _saved = false;

  /// An unknown outcome: whether Taskwarrior was on before it.
  bool? _unknown;

  /// A pending key adopted by a sync while this is open.
  ({bool taskwarrior})? _finished;

  SyncController? _sync;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final sync = PrioScope.of(context).sync;
    if (sync != _sync) {
      _sync?.removeListener(_synced);
      _sync = sync..addListener(_synced);
      _settles = sync.keySettles;
    }
  }

  @override
  void dispose() {
    _sync?.removeListener(_synced);
    // The key goes with the state.
    _shown = null;
    super.dispose();
  }

  /// The settles seen so far: a new one means a sync settled this device's
  /// pending key (the web's `keySettled`). The app's notice says so and how
  /// many changes it added; this only updates the panel.
  int? _settles;

  void _synced() {
    final sync = _sync;
    if (sync == null || !mounted) return;
    final seen = _settles;
    _settles = sync.keySettles;
    if (seen == null || seen == sync.keySettles) {
      setState(() {}); // the status (Cancel the key replacement)
      return;
    }
    setState(() {
      if (sync.lastKeySettled == KeySettled.adopted) {
        _finished = (taskwarrior: _unknown ?? widget.taskwarrior);
      }
      _unknown = null;
    });
    widget.onReplaced();
  }

  Future<void> _show() async {
    final accounts = PrioScope.of(context).accounts;
    ShownKey? key;
    final ok = await showPasswordPrompt(
      context,
      title: 'Show encryption key',
      confirmLabel: 'Show',
      onSubmit: (password) async => key = await accounts.showKey(password),
    );
    if (ok && key != null && mounted) {
      setState(() => _shown = _ShownKey(key!));
    }
  }

  Future<void> _replace() async {
    final accounts = PrioScope.of(context).accounts;
    final taskwarrior = widget.taskwarrior;
    setState(() {
      _unknown = null;
      _finished = null;
    });
    RotateOutcome? out;
    final ok = await showPasswordPrompt(
      context,
      title: 'Replace encryption key?',
      message: rotationWarningText,
      confirmLabel: 'Replace key',
      destructive: true,
      busyText: _replacingText,
      onSubmit: (password) async => out = await accounts.rotateKey(password),
    );
    if (!ok || !mounted) return;
    switch (out) {
      case RotateUnknown():
        setState(() => _unknown = taskwarrior);
      case final RotateDone done:
        setState(() {
          _saved = false;
          _shown = _Replaced(done, taskwarrior: taskwarrior);
        });
        widget.onReplaced();
      case null:
        break;
    }
  }

  void _hide() => setState(() {
    _shown = null;
    _saved = false;
  });

  @override
  Widget build(BuildContext context) {
    final scope = PrioScope.of(context);
    final can = widget.ready && widget.confirmed;
    final scheme = Theme.of(context).colorScheme;
    final shown = _shown;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (shown == null)
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              OutlinedButton(
                onPressed: can ? _show : null,
                child: const Text('Show encryption key'),
              ),
              TextButton(
                style: TextButton.styleFrom(foregroundColor: scheme.error),
                onPressed: can ? _replace : null,
                child: const Text('Replace encryption key'),
              ),
            ],
          ),
        if (_unknown != null && shown == null)
          NoteBox(text: _unknownText, warning: true),
        if (_finished case final f? when shown == null)
          NoteBox(
            text: [
              _finishedText,
              if (f.taskwarrior) taskwarriorOffText,
            ].join(' '),
          ),
        if (rotationPending(scope.sync.status)) ...[
          const SizedBox(height: 8),
          CancelRotation(onSettled: widget.onReplaced),
        ],
        if (shown case _ShownKey(:final key)) ...[
          const Text('Your encryption key, as 24 words:'),
          const SizedBox(height: 12),
          WordsGrid(words: key.words),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: CopyButton(
              key: const ValueKey('copy-words'),
              text: key.words,
              secret: true,
            ),
          ),
          const SizedBox(height: 8),
          Text(
            '43-character key',
            style: Theme.of(context).textTheme.labelLarge,
          ),
          SelectableText(key.raw),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: CopyButton(
              key: const ValueKey('copy-raw-key'),
              text: key.raw,
              secret: true,
            ),
          ),
          const SizedBox(height: 8),
          const NoteBox(text: saveWordsText, warning: true),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: TextButton(onPressed: _hide, child: const Text('Hide')),
          ),
        ],
        if (shown case _Replaced(:final done, :final taskwarrior)) ...[
          if (done.earlier) const NoteBox(text: _earlierText),
          const Text('Your new encryption key, as 24 words:'),
          const SizedBox(height: 12),
          WordsGrid(words: done.words),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: CopyButton(
              key: const ValueKey('copy-words'),
              text: done.words,
              secret: true,
            ),
          ),
          const NoteBox(text: saveWordsText, warning: true),
          if (done.applied > 0) ...[
            const SizedBox(height: 8),
            Text(changesAdded(done.applied)),
          ],
          if (taskwarrior) ...[
            const SizedBox(height: 8),
            const Text(taskwarriorOffText),
          ],
          CheckboxListTile(
            value: _saved,
            onChanged: (v) => setState(() => _saved = v ?? false),
            title: const Text("I've saved them"),
            controlAffinity: ListTileControlAffinity.leading,
            contentPadding: EdgeInsets.zero,
          ),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: FilledButton(
              onPressed: _saved ? _hide : null,
              child: const Text('Done'),
            ),
          ),
        ],
      ],
    );
  }
}
