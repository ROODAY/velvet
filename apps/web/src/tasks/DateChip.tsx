import { Box, IconButton } from "@mui/material";
import { visuallyHidden } from "@mui/utils";
import type { When } from "../core/generated/When";
import { Icon } from "../app/Icon";
import { deadlineLabel, nextLabel, todayYmd, whenLabel } from "../lib/dateLabels";

const chipSx = {
  display: "inline-flex",
  alignItems: "center",
  gap: 0.5,
  height: 24,
  px: 1,
  maxWidth: "100%",
  borderRadius: 3,
  border: "1px solid",
  fontSize: 12,
  fontWeight: 500,
  lineHeight: 1,
  whiteSpace: "nowrap",
} as const;

type Common = { now: Date; tz: string; onClear?: () => void };

export function Clear({ onClear, label }: { onClear: () => void; label: string }) {
  return (
    <IconButton size="small" aria-label={label} onClick={onClear} sx={{ p: 0, ml: 0.25, color: "inherit" }}>
      <Icon name="close" size={14} />
    </IconButton>
  );
}

/** The date (and time) chip; an overdue one is red, today's accent-coloured, others neutral. */
export function DateChip({ when, overdue, repeating, nagging, now, tz, onClear }: Common & { when: When; overdue?: boolean; repeating?: boolean; nagging?: boolean }) {
  const label = whenLabel(when, now, tz);
  if (label === "") return null; // malformed value: the task still renders, without a chip
  const today = "AllDay" in when ? when.AllDay === todayYmd(now, tz) : todayYmd(new Date(Date.parse(when.At)), tz) === todayYmd(now, tz);
  return (
    <Box
      data-testid="date-chip"
      sx={{
        ...chipSx,
        color: overdue ? "error.main" : today ? "primary.main" : "text.secondary",
        borderColor: overdue ? "error.main" : today ? "primary.main" : "divider",
      }}
    >
      <Icon name="schedule" size={14} />
      {overdue && <span style={visuallyHidden}>Overdue:</span>}
      <span data-testid="chip-label">{label}</span>
      {repeating && <Icon name="repeat" size={14} />}
      {nagging && <Icon name="notifications" size={14} />}
      {onClear && <Clear onClear={onClear} label="Clear date" />}
    </Box>
  );
}

/** The deadline chip; red once its day has passed. */
export function DeadlineChip({ deadline, now, tz, onClear }: Common & { deadline: string }) {
  const label = deadlineLabel(deadline, now, tz);
  if (label === "") return null;
  const overdue = deadline < todayYmd(now, tz);
  return (
    <Box data-testid="deadline-chip" sx={{ ...chipSx, color: overdue ? "error.main" : "text.secondary", borderColor: overdue ? "error.main" : "divider" }}>
      <Icon name="target" size={14} />
      {overdue && <span style={visuallyHidden}>Overdue:</span>}
      <span data-testid="chip-label">{label}</span>
      {onClear && <Clear onClear={onClear} label="Clear deadline" />}
    </Box>
  );
}

/** On a completed repeating task: when its successor is due. */
export function NextChip({ next, now, tz }: Common & { next: When }) {
  const label = nextLabel(next, now, tz);
  if (label === "") return null;
  return (
    <Box data-testid="next-chip" sx={{ ...chipSx, color: "text.secondary", borderColor: "divider" }}>
      <Icon name="repeat" size={14} />
      <span data-testid="chip-label">{label}</span>
    </Box>
  );
}
