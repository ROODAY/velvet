import 'package:flutter/material.dart';

import '../../rust/api/types.dart';
import '../scope.dart';

/// The shortest password the forms accept (the server's minimum), in
/// characters.
const minPassword = 8;

/// Whether [password] is long enough to submit.
bool longEnough(String password) => password.runes.length >= minPassword;

/// The label of each score (0 and 1 are both "Weak"), as the web's.
const _labels = ['Weak', 'Weak', 'Fair', 'Good', 'Strong'];

/// The strength check's inputs for [email]: the address and its local part.
List<String> strengthInputs(String email) {
  final local = email.split('@').first;
  return [email, local].where((s) => s.isNotEmpty).toList();
}

/// How guessable [password] is: four segments and a label, the warning and
/// suggestions under it. Advice only: it never blocks a submit, except that
/// under [minPassword] characters it says so (the form disables submit).
/// Asks the bridge's local, synchronous `strength` on each change.
class StrengthMeter extends StatefulWidget {
  const StrengthMeter({super.key, required this.password, required this.email});

  final String password;
  final String email;

  @override
  State<StrengthMeter> createState() => _StrengthMeterState();
}

class _StrengthMeterState extends State<StrengthMeter> {
  /// The last answer and what it was for: only re-asked when either changes.
  ({String password, String email, StrengthDto? strength})? _last;

  StrengthDto? _measure() {
    final last = _last;
    if (last != null &&
        last.password == widget.password &&
        last.email == widget.email) {
      return last.strength;
    }
    StrengthDto? strength;
    try {
      strength = VelvetScope.of(
        context,
      ).engine.strength(widget.password, strengthInputs(widget.email));
    } on Object {
      // Advice only: without an answer the bar stays empty.
      strength = null;
    }
    _last = (
      password: widget.password,
      email: widget.email,
      strength: strength,
    );
    return strength;
  }

  Color _color(ColorScheme scheme, int score) => switch (score) {
    0 || 1 => scheme.error,
    2 => Colors.orange.shade700,
    3 => Colors.lightGreen.shade600,
    _ => Colors.green.shade700,
  };

  @override
  Widget build(BuildContext context) {
    final password = widget.password;
    final text = Theme.of(context).textTheme;
    final scheme = Theme.of(context).colorScheme;
    final muted = text.bodySmall?.copyWith(color: scheme.onSurfaceVariant);
    if (password.isEmpty) return const SizedBox.shrink();
    if (!longEnough(password)) {
      return Text('At least $minPassword characters.', style: muted);
    }
    final strength = _measure();
    final score = strength?.score.clamp(0, 4);
    final label = score == null ? '' : _labels[score];
    final filled = score == null ? 0 : (score < 1 ? 1 : score);
    final on = score == null ? null : _color(scheme, score);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Row(
          children: [
            Expanded(
              child: Semantics(
                label: 'Password strength',
                value: score == null ? 'Checking' : label,
                child: Row(
                  children: [
                    for (var i = 0; i < 4; i++) ...[
                      if (i > 0) const SizedBox(width: 4),
                      Expanded(
                        child: Container(
                          key: ValueKey('strength-segment-$i'),
                          height: 4,
                          decoration: BoxDecoration(
                            color: i < filled && on != null
                                ? on
                                : scheme.surfaceContainerHighest,
                            borderRadius: BorderRadius.circular(2),
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ),
            const SizedBox(width: 8),
            SizedBox(
              width: 52,
              child: Text(
                label,
                textAlign: TextAlign.right,
                style: text.bodySmall,
              ),
            ),
          ],
        ),
        if (strength?.warning case final warning? when warning.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Text(warning, style: muted),
          ),
        for (final s in strength?.suggestions ?? const <String>[])
          Padding(
            padding: const EdgeInsets.only(top: 2),
            child: Text(s, style: muted),
          ),
      ],
    );
  }
}
