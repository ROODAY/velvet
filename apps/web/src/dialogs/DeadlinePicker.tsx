import { useState } from "react";
import { Box, Button, Popover } from "@mui/material";
import { todayYmd } from "../lib/dateLabels";
import { Calendar } from "./calendar";

type Props = {
  anchorEl: HTMLElement | null;
  /** The current deadline, or null. */
  value: string | null;
  now: Date;
  tz: string;
  onDone(ymd: string): void;
  onClose(): void;
};

/** A date-only calendar with Cancel and Done. */
export function DeadlinePicker({ anchorEl, value, now, tz, onDone, onClose }: Props) {
  return (
    <Popover open={anchorEl !== null} anchorEl={anchorEl} onClose={onClose} anchorOrigin={{ vertical: "bottom", horizontal: "left" }} slotProps={{ paper: { sx: { maxHeight: "calc(100% - 32px)" } } }}>
      <Body value={value} today={todayYmd(now, tz)} onDone={onDone} onClose={onClose} />
    </Popover>
  );
}

function Body({ value, today, onDone, onClose }: { value: string | null; today: string; onDone(ymd: string): void; onClose(): void }) {
  const [picked, setPicked] = useState<string | null>(value);
  return (
    <Box sx={{ p: 1 }} data-testid="deadline-picker">
      <Calendar value={picked} onChange={setPicked} defaultYmd={today} />
      <Box sx={{ display: "flex", justifyContent: "flex-end", gap: 1, p: 1 }}>
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="contained" disabled={picked === null} onClick={() => picked && onDone(picked)} sx={{ borderRadius: 5, boxShadow: "none" }}>
          Done
        </Button>
      </Box>
    </Box>
  );
}
