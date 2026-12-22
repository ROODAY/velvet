/** The intervals (minutes) "Keep reminding" offers. Another one, set with the CLI or Taskwarrior, is kept and shown. */
const NAG_CHOICES = [5, 15, 30, 60];

/** The choices, with `current` among them when it is another one. */
export function nagChoices(current: number | null): number[] {
  return [...new Set([...NAG_CHOICES, ...(current === null ? [] : [current])])].sort((a, b) => a - b);
}

/** "Every 15 min", "Every hour", "Every 2 hours". */
export function nagLabel(minutes: number): string {
  if (minutes === 60) return "Every hour";
  if (minutes % 60 === 0) return `Every ${minutes / 60} hours`;
  return `Every ${minutes} min`;
}
