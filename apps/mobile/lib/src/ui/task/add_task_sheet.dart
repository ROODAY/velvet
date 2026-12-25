import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../core/engine.dart' show VelvetException;
import '../../rust/api/types.dart';
import '../../util/date_labels.dart';
import '../../util/priorities.dart';
import '../common/menu_sheet.dart';
import '../common/run_command.dart';
import '../error_text.dart';
import '../home/chips.dart' show priorityIcon;
import '../scope.dart';
import '../theme.dart';
import 'date_fields.dart' show OutlinedInputChip;
import 'date_time_picker.dart';
import 'repeat_blocked.dart';

/// Whether the sheet for a new task (not a subtask) is showing.
bool get addTaskSheetOpen => _open > 0;
int _open = 0;

/// The add-task bottom sheet: a title, an optional details field, a row of
/// icons (details, date/time, priority, star) and Save. There is no deadline here. Pops
/// with true once the task is added. A draft asks before it is discarded.
/// With [pickList] the sheet also offers the lists; [list] is the first choice.
/// [when] is the date it starts with. A draft kept from when the app was left
/// comes first, whatever was asked for, unless it is for a subtask.
Future<bool> showAddTaskSheet(
  BuildContext context,
  ListKeyDto list, {
  String? parent,
  bool starred = false,
  bool pickList = false,
  WhenDto? when,
}) async {
  final top = parent == null ? 1 : 0;
  final scope = VelvetScope.of(context);
  final draft = parent == null ? scope.settings.addDraft : null;
  if (draft != null) {
    // Its list or its task may be gone by now.
    if (scope.views.lists.any((l) => l.key == draft.list)) list = draft.list;
    if (_taskExists(scope, draft.parent)) parent = draft.parent;
    pickList = parent == null;
  }
  _open += top;
  try {
    final added = await showModalBottomSheet<bool>(
      context: context,
      isScrollControlled: true,
      enableDrag: false,
      useSafeArea: true,
      builder: (_) => _AddSheet(
        list: list,
        parent: parent,
        starred: starred,
        pickList: pickList,
        when: when,
        draft: draft,
      ),
    );
    return added ?? false;
  } finally {
    _open -= top;
  }
}

bool _taskExists(VelvetScope scope, String? id) {
  try {
    return id != null && scope.engine.task(id) != null;
  } on VelvetException {
    return false;
  }
}

/// A title is one line of text, however it is shown: pasted line breaks become
/// spaces, as on the web.
final _oneLine = TextInputFormatter.withFunction((_, value) {
  String clean(String s) => s.replaceAll(RegExp(r'[\r\n]+'), ' ');
  final text = clean(value.text);
  if (text == value.text) return value;
  final at = value.selection.extentOffset;
  return TextEditingValue(
    text: text,
    selection: TextSelection.collapsed(
      offset: at < 0 ? text.length : clean(value.text.substring(0, at)).length,
    ),
  );
});

class _AddSheet extends StatefulWidget {
  const _AddSheet({
    required this.list,
    this.parent,
    required this.starred,
    required this.pickList,
    this.when,
    this.draft,
  });

  final ListKeyDto list;
  final String? parent;
  final bool starred;
  final bool pickList;
  final WhenDto? when;

  /// What it is filled in with.
  final NewTaskDto? draft;

  @override
  State<_AddSheet> createState() => _AddSheetState();
}

class _AddSheetState extends State<_AddSheet> with WidgetsBindingObserver {
  late final _title = TextEditingController(text: widget.draft?.title);
  late final _details = TextEditingController(text: widget.draft?.details);
  final _detailsFocus = FocusNode();
  late bool _showDetails = _details.text.isNotEmpty;
  late WhenDto? _when = widget.draft == null ? widget.when : widget.draft!.when;
  late RepeatRuleDto? _repeat = widget.draft?.repeat;
  late int? _nag = widget.draft?.nag;
  late String? _priority = widget.draft?.priority;
  late bool _starred = widget.draft?.starred ?? widget.starred;
  late ListKeyDto _list = widget.list;
  bool _busy = false;
  String? _error;

  /// Saved or discarded: nothing is kept any more while the sheet slides away.
  bool _done = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // Android may stop the app while it is in the background.
    if (_done ||
        state != AppLifecycleState.paused &&
            state != AppLifecycleState.inactive) {
      return;
    }
    VelvetScope.of(context).settings.addDraft = _hasDraft ? _task() : null;
  }

  void _forgetDraft(VelvetScope scope) {
    _done = true;
    scope.settings.addDraft = null;
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _title.dispose();
    _details.dispose();
    _detailsFocus.dispose();
    super.dispose();
  }

  bool get _canSave => _title.text.trim().isNotEmpty && !_busy;

  bool get _hasDraft =>
      _title.text.trim().isNotEmpty ||
      _details.text.trim().isNotEmpty ||
      _when != widget.when ||
      _priority != null ||
      _starred != widget.starred;

  NewTaskDto _task() => NewTaskDto(
    list: _list,
    parent: widget.parent,
    title: _title.text.trim(),
    details: _details.text.trim(),
    when: _when,
    starred: _starred,
    priority: _priority,
    repeat: _repeat,
    nag: _nag,
    tags: const [],
  );

  void _openDetails() {
    setState(() => _showDetails = true);
    // The field exists only after this frame; the title holds the focus until
    // then, so autofocus on the new field would be ignored.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _detailsFocus.requestFocus();
    });
  }

  Future<void> _pickList() async {
    final pick = await showMenuSheet<ListKeyDto>(
      context,
      header: 'Add to',
      options: [
        for (final l in VelvetScope.of(context).views.lists) (l.key, l.name),
      ],
      selected: _list,
    );
    if (pick != null && mounted) setState(() => _list = pick);
  }

  Future<void> _pickDate() async {
    final pick = await showDateTimePicker(
      context,
      when: _when,
      repeat: _repeat,
      nag: _nag,
      repeatBlocked: repeatBlocked(
        isSubtask: widget.parent != null,
        hasSubtasks: false,
        deadline: null,
        repeating: false,
      ),
    );
    if (pick == null || !mounted) return;
    setState(() {
      _when = pick.when;
      _repeat = pick.repeat;
      _nag = pick.nag;
    });
  }

  Future<void> _pickPriority() async {
    // Null is a sheet closed without a choice, so none is ''.
    final pick = await showMenuSheet<String>(
      context,
      header: 'Priority',
      options: [('', 'None'), ...priorities],
      selected: _priority ?? '',
    );
    if (pick == null || !mounted) return;
    setState(() => _priority = pick.isEmpty ? null : pick);
  }

  Future<void> _save() async {
    if (!_canSave) return;
    final scope = VelvetScope.of(context);
    final navigator = Navigator.of(context);
    setState(() {
      _busy = true;
      _error = null;
    });
    final out = await runCommand(
      scope,
      CommandDto.addTask(_task()),
      failed: (f) {
        if (mounted) {
          setState(() {
            _busy = false;
            _error = f.kind == 'invalid_input'
                ? failureSentence(f)
                : "Couldn't add the task";
          });
        }
      },
    );
    if (out == null) return;
    _forgetDraft(scope);
    if (mounted) navigator.pop(true);
  }

  Future<void> _confirmDiscard() async {
    final discard = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Discard current task?'),
        content: const Text(
          'Are you sure that you want to discard the current draft?',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            child: const Text('Discard'),
          ),
        ],
      ),
    );
    if (discard != true || !mounted) return;
    _forgetDraft(VelvetScope.of(context));
    Navigator.of(context).pop(false);
  }

  @override
  Widget build(BuildContext context) {
    final scope = VelvetScope.of(context);
    final s = Theme.of(context).colorScheme;
    final now = scope.clock.now();
    final when = _when;
    final priority = _priority;
    return PopScope(
      canPop: !_hasDraft,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) {
          _confirmDiscard();
        } else if (!_hasDraft) {
          _forgetDraft(scope);
        }
      },
      child: Padding(
        padding: EdgeInsets.only(
          bottom: MediaQuery.of(context).viewInsets.bottom,
        ),
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (widget.pickList)
                TextButton.icon(
                  onPressed: _pickList,
                  iconAlignment: IconAlignment.end,
                  icon: const Icon(Icons.arrow_drop_down),
                  label: Text(
                    scope.views.lists
                            .where((l) => l.key == _list)
                            .map((l) => l.name)
                            .firstOrNull ??
                        'My Tasks',
                  ),
                ),
              CallbackShortcuts(
                // A field of several lines would take a keyboard's Enter as a
                // line break.
                bindings: {
                  const SingleActivator(LogicalKeyboardKey.enter): _save,
                  const SingleActivator(LogicalKeyboardKey.numpadEnter): _save,
                },
                child: TextField(
                  controller: _title,
                  autofocus: true,
                  minLines: 1,
                  maxLines: null,
                  // Not the multiline type: its Enter key adds a line break.
                  keyboardType: TextInputType.text,
                  inputFormatters: [_oneLine],
                  textCapitalization: TextCapitalization.sentences,
                  textInputAction: TextInputAction.done,
                  onChanged: (_) => setState(() => _error = null),
                  onSubmitted: (_) => _save(),
                  style: const TextStyle(fontSize: 18),
                  decoration: const InputDecoration(
                    hintText: 'New task',
                    border: InputBorder.none,
                  ),
                ),
              ),
              if (_showDetails)
                TextField(
                  controller: _details,
                  focusNode: _detailsFocus,
                  minLines: 1,
                  maxLines: 4,
                  textCapitalization: TextCapitalization.sentences,
                  onChanged: (_) => setState(() {}),
                  decoration: const InputDecoration(
                    hintText: 'Add details',
                    border: InputBorder.none,
                  ),
                ),
              if (when != null)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  child: OutlinedInputChip(
                    label: whenLabel(when, now, tz.local),
                    onPressed: _pickDate,
                    onDeleted: () => setState(() {
                      _when = null;
                      _repeat = null;
                      _nag = null;
                    }),
                    deleteButtonTooltipMessage: 'Clear date',
                  ),
                ),
              if (_error != null)
                Text(_error!, style: TextStyle(color: s.error)),
              Row(
                children: [
                  IconButton(
                    tooltip: 'Add details',
                    onPressed: _openDetails,
                    icon: const Icon(Icons.notes),
                  ),
                  IconButton(
                    tooltip: 'Set date/time',
                    onPressed: _pickDate,
                    icon: const Icon(Icons.schedule),
                  ),
                  IconButton(
                    tooltip: priority == null
                        ? 'Set priority'
                        : 'Priority: ${priorityLabel(priority)}',
                    onPressed: _pickPriority,
                    icon: priority == null
                        ? const Icon(Icons.outlined_flag)
                        : Icon(
                            priorityIcon(priority),
                            color: priorityColor(s, priority),
                          ),
                  ),
                  IconButton(
                    tooltip: _starred ? 'Starred' : 'Not starred',
                    onPressed: () => setState(() => _starred = !_starred),
                    icon: Icon(
                      _starred ? Icons.star : Icons.star_border,
                      color: _starred ? s.primary : null,
                    ),
                  ),
                  const Spacer(),
                  TextButton(
                    onPressed: _canSave ? _save : null,
                    child: const Text('Save'),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}
