import 'package:flutter/material.dart';
import 'package:timezone/timezone.dart' as tz;

import '../../core/engine.dart';
import '../../rust/api/types.dart';
import '../../util/repeat_presets.dart';
import '../../util/when_parts.dart';
import '../scope.dart';
import 'date_fields.dart';
import '../theme.dart';

/// What the Repeats page hands back: the rule, and the (possibly changed)
/// date and time of the task.
class RepeatResult {
  const RepeatResult(this.rule, this.when);
  final RepeatRuleDto rule;
  final WhenDto when;
}

/// The full-screen "Repeats" page. Done asks the core (`checkRepeat`) first
/// and stays open showing its message when the core refuses. Back returns
/// null and leaves whatever opened it (the date dialog) as it was.
Future<RepeatResult?> showRepeatDialog(
  BuildContext context, {
  RepeatRuleDto? rule,
  WhenDto? when,
  String? deadline,
}) {
  return Navigator.of(context).push<RepeatResult>(
    MaterialPageRoute(
      fullscreenDialog: true,
      builder: (_) => _RepeatPage(rule: rule, when: when, deadline: deadline),
    ),
  );
}

class _RepeatPage extends StatefulWidget {
  const _RepeatPage({this.rule, this.when, this.deadline});

  final RepeatRuleDto? rule;
  final WhenDto? when;
  final String? deadline;

  @override
  State<_RepeatPage> createState() => _RepeatPageState();
}

class _RepeatPageState extends State<_RepeatPage> {
  late WhenParts _start;
  late RepeatForm _form;
  late final TextEditingController _interval;
  late final TextEditingController _after;
  String? _error;
  bool _busy = false;
  bool _init = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_init) return;
    _init = true;
    final scope = PrioScope.of(context);
    _start = whenToParts(widget.when, scope.clock.now(), tz.local);
    final r = widget.rule;
    _form = r == null ? defaultForm(_start.ymd) : ruleToForm(r, _start.ymd);
    if (r == null) {
      // A new rule starts as weekly on the start day, as Google's does not
      // ask for a day first.
      _form = _form.copyWith(
        freq: FreqDto.weekly,
        weekdays: [weekdayCodes[weekdayIndexOf(_start.ymd)]],
      );
    }
    _interval = TextEditingController(text: '${_form.interval}');
    _after = TextEditingController(text: '${_form.endAfter}');
  }

  @override
  void dispose() {
    _interval.dispose();
    _after.dispose();
    super.dispose();
  }

  void _set(RepeatForm f) => setState(() {
    _form = f;
    _error = null;
  });

  int? _int(TextEditingController c) {
    final n = int.tryParse(c.text.trim());
    return n != null && n >= 1 ? n : null;
  }

  bool get _valid =>
      _int(_interval) != null &&
      (_form.endKind != EndKind.after || _int(_after) != null);

  void _changeFreq(FreqDto freq) => _set(
    _form.copyWith(
      freq: freq,
      weekdays: freq == FreqDto.weekly && _form.weekdays.isEmpty
          ? [weekdayCodes[weekdayIndexOf(_start.ymd)]]
          : _form.weekdays,
    ),
  );

  Future<void> _done() async {
    if (!_valid || _busy) return;
    final scope = PrioScope.of(context);
    final navigator = Navigator.of(context);
    final form = _form.copyWith(
      interval: _int(_interval),
      endAfter: _form.endKind == EndKind.after ? _int(_after) : null,
    );
    final rule = formToRule(form, _start.ymd);
    final when = partsToWhen(_start, tz.local);
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      scope.engine.checkRepeat(rule, when, widget.deadline);
    } on PrioException catch (e) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _error = e.message;
      });
      return;
    } on Object {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _error = 'Couldn\'t check this repeat';
      });
      return;
    }
    navigator.pop(RepeatResult(rule, when));
  }

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    final page = cardColor(s);
    final plural = _form.interval != 1;
    return Scaffold(
      backgroundColor: page,
      appBar: AppBar(
        backgroundColor: page,
        leading: BackButton(onPressed: () => Navigator.of(context).pop()),
        title: const Text('Repeats'),
        actions: [
          TextButton(
            onPressed: _valid && !_busy ? _done : null,
            child: const Text('Done'),
          ),
          const SizedBox(width: 8),
        ],
      ),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Row(
            children: [
              const Text('Every', style: TextStyle(fontSize: 16)),
              const SizedBox(width: 12),
              SizedBox(
                width: 72,
                child: TextField(
                  key: const Key('repeat-interval'),
                  controller: _interval,
                  keyboardType: TextInputType.number,
                  textAlign: TextAlign.center,
                  decoration: const InputDecoration(
                    isDense: true,
                    border: OutlineInputBorder(),
                  ),
                  onChanged: (_) => setState(() {
                    final n = _int(_interval);
                    if (n != null) _form = _form.copyWith(interval: n);
                    _error = null;
                  }),
                ),
              ),
              const SizedBox(width: 12),
              DropdownButton<FreqDto>(
                value: _form.freq,
                onChanged: (f) => f == null ? null : _changeFreq(f),
                items: [
                  for (final (f, u) in const [
                    (FreqDto.daily, 'day'),
                    (FreqDto.weekly, 'week'),
                    (FreqDto.monthly, 'month'),
                    (FreqDto.yearly, 'year'),
                  ])
                    DropdownMenuItem(
                      value: f,
                      child: Text(plural ? '${u}s' : u),
                    ),
                ],
              ),
            ],
          ),
          if (_form.freq == FreqDto.weekly) ...[
            const SizedBox(height: 16),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: [
                for (var i = 0; i < 7; i++)
                  _DayCircle(
                    letter: weekdayNames[i][0],
                    label: weekdayNames[i],
                    selected: _form.weekdays.contains(weekdayCodes[i]),
                    onTap: () {
                      final w = weekdayCodes[i];
                      final cur = [..._form.weekdays];
                      cur.contains(w) ? cur.remove(w) : cur.add(w);
                      _set(_form.copyWith(weekdays: cur));
                    },
                  ),
              ],
            ),
          ],
          if (_form.freq == FreqDto.monthly) ...[
            const SizedBox(height: 8),
            RadioGroup<MonthlyKind>(
              groupValue: _form.monthlyKind,
              onChanged: (k) =>
                  k == null ? null : _set(_form.copyWith(monthlyKind: k)),
              child: Column(
                children: [
                  RadioListTile<MonthlyKind>(
                    value: MonthlyKind.day,
                    title: Text(
                      'Monthly on day ${int.parse(_start.ymd.substring(8))}',
                    ),
                  ),
                  RadioListTile<MonthlyKind>(
                    value: MonthlyKind.nth,
                    title: Text('Monthly on ${nthLabel(_start.ymd)}'),
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: 16),
          TimeField(
            hour: _start.hour,
            minute: _start.minute,
            now: tz.TZDateTime.from(
              PrioScope.of(context).clock.now(),
              tz.local,
            ),
            onChanged: (t) => setState(() {
              _start = t == null
                  ? _start.withoutTime()
                  : _start.withTime(t.hour, t.minute);
              _error = null;
            }),
          ),
          const SizedBox(height: 16),
          DateField(
            label: 'Starts',
            ymd: _start.ymd,
            onChanged: (y) => setState(() {
              _start = _start.withYmd(y);
              _error = null;
            }),
          ),
          const SizedBox(height: 16),
          const Text('Ends', style: TextStyle(fontSize: 16)),
          RadioGroup<EndKind>(
            groupValue: _form.endKind,
            onChanged: (k) =>
                k == null ? null : _set(_form.copyWith(endKind: k)),
            child: Column(
              children: [
                const RadioListTile<EndKind>(
                  value: EndKind.never,
                  title: Text('Never'),
                ),
                RadioListTile<EndKind>(
                  value: EndKind.on,
                  title: Row(
                    children: [
                      const Text('On'),
                      const SizedBox(width: 16),
                      Expanded(
                        child: DateField(
                          label: 'Ends on',
                          ymd: _form.endOn,
                          onChanged: (y) => _set(
                            _form.copyWith(endOn: y, endKind: EndKind.on),
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
                RadioListTile<EndKind>(
                  value: EndKind.after,
                  title: Row(
                    children: [
                      const Text('After'),
                      const SizedBox(width: 16),
                      SizedBox(
                        width: 72,
                        child: TextField(
                          key: const Key('repeat-after'),
                          controller: _after,
                          keyboardType: TextInputType.number,
                          textAlign: TextAlign.center,
                          decoration: const InputDecoration(
                            isDense: true,
                            border: OutlineInputBorder(),
                          ),
                          onTap: () => setState(
                            () =>
                                _form = _form.copyWith(endKind: EndKind.after),
                          ),
                          onChanged: (_) => setState(() {
                            _form = _form.copyWith(endKind: EndKind.after);
                            _error = null;
                          }),
                        ),
                      ),
                      const SizedBox(width: 12),
                      const Flexible(child: Text('occurrences')),
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(
                _error!,
                style: TextStyle(color: s.error, fontSize: 14),
              ),
            ),
        ],
      ),
    );
  }
}

class _DayCircle extends StatelessWidget {
  const _DayCircle({
    required this.letter,
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String letter;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final s = Theme.of(context).colorScheme;
    return Semantics(
      label: label,
      selected: selected,
      button: true,
      excludeSemantics: true,
      child: InkResponse(
        onTap: onTap,
        radius: 24,
        child: Container(
          width: 40,
          height: 40,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: selected ? s.primary : Colors.transparent,
            border: Border.all(color: selected ? s.primary : s.outlineVariant),
          ),
          child: Text(
            letter,
            style: TextStyle(color: selected ? s.onPrimary : s.onSurface),
          ),
        ),
      ),
    );
  }
}
