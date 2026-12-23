/// Velvet's priorities as Taskwarrior stores them, the lowest first, with
/// their names. Any other value is one of the user's own, from Taskwarrior:
/// Velvet shows it and doesn't set it. Decide by the value, never by the name:
/// one of the user's own can be spelled "High".
const priorities = <(String, String)>[
  ('L', 'Low'),
  ('M', 'Medium'),
  ('H', 'High'),
];

bool isOwnPriority(String p) => !priorities.any((v) => v.$1 == p);

/// High, Medium or Low; one of the user's own is its own text; none is
/// "No priority".
String priorityLabel(String? p) {
  if (p == null) return 'No priority';
  for (final (value, label) in priorities) {
    if (value == p) return label;
  }
  return p;
}
