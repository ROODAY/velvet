import { useState } from "react";
import { Box, Button, ButtonBase, MenuItem, Popover, Select, Typography } from "@mui/material";
import type { RepeatRule } from "../core/generated/RepeatRule";
import type { When } from "../core/generated/When";
import { Icon } from "../app/Icon";
import type { Clock } from "../lib/clock";
import { todayYmd } from "../lib/dateLabels";
import { nagChoices, nagLabel } from "../lib/nag";
import { repeatSummary } from "../lib/repeat";
import { partsToWhen, whenToParts } from "../lib/whenParts";
import { Calendar } from "./calendar";
import { RepeatDialog } from "./RepeatDialog";
import { TimeField } from "./TimeField";

type Props = {
  anchorEl: HTMLElement | null;
  when: When | null;
  rule: RepeatRule | null;
  /** Minutes between reminders until done, or null. Android does it; here it is only set. */
  nag: number | null;
  /** Why this task can't repeat, or null when it can. With text, the Repeat control is disabled and the text shows under it. */
  repeatBlocked: string | null;
  /** Asks the core whether a repeat would save; resolves its error message (shown in the repeat dialog) or undefined. */
  checkRepeat?(rule: RepeatRule, when: When): Promise<string | undefined>;
  now: Date;
  tz: string;
  onDone(when: When, rule: RepeatRule | null, nag: number | null): void;
  onClose(): void;
  /** After the popover has finished closing (the caller can then move focus). */
  onClosed?(): void;
};

/** Calendar, "Set time", "Repeat" and "Keep reminding", with Cancel and Done. */
export function DateTimePicker({ anchorEl, onClosed, ...rest }: Props) {
  return (
    <Popover
      open={anchorEl !== null}
      anchorEl={anchorEl}
      onClose={rest.onClose}
      anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
      slotProps={{ transition: { onExited: onClosed }, paper: { sx: { maxHeight: "calc(100% - 32px)" } } }}
    >
      {/* Mounted per open, so each open starts from the current values. */}
      <Body {...rest} />
    </Popover>
  );
}

function Body({ when, rule: rule0, nag: nag0, repeatBlocked, checkRepeat, now, tz, onDone, onClose }: Omit<Props, "anchorEl">) {
  const start = whenToParts(when, now, tz);
  const [ymd, setYmd] = useState(start.ymd);
  const [time, setTime] = useState<Clock | null>(start.time);
  const [rule, setRule] = useState<RepeatRule | null>(rule0);
  const [nag, setNag] = useState<number | null>(nag0);
  const [repeating, setRepeating] = useState(false);

  return (
    <Box sx={{ p: 1, width: 316 }} data-testid="datetime-picker">
      <Calendar value={ymd} onChange={setYmd} today={todayYmd(now, tz)} />
      <Box sx={{ display: "flex", alignItems: "center", gap: 1.5, px: 1.5, mt: 1 }}>
        <Icon name="schedule" size={20} />
        <TimeField value={time} onChange={setTime} label="Set time" placeholder="Set time" clearable />
      </Box>
      <ButtonBase
        onClick={() => setRepeating(true)}
        disabled={repeatBlocked !== null}
        aria-label="Repeat"
        sx={{ display: "flex", justifyContent: "flex-start", gap: 1.5, px: 1.5, mt: 1, height: 40, width: "100%", borderRadius: 1, "&.Mui-disabled": { opacity: 0.5 } }}
      >
        <Icon name="repeat" size={20} />
        <Typography component="span" sx={{ fontSize: 14 }}>
          {rule ? repeatSummary(rule) : "Repeat"}
        </Typography>
      </ButtonBase>
      {repeatBlocked !== null && (
        <Typography data-testid="repeat-blocked" sx={{ fontSize: 12, color: "text.secondary", pl: 6.5, pr: 1.5 }}>
          {repeatBlocked}
        </Typography>
      )}
      <Box sx={{ display: "flex", alignItems: "center", gap: 1.5, px: 1.5, mt: 1, height: 40 }}>
        <Icon name="notifications" size={20} />
        <Select<number | "">
          variant="standard"
          disableUnderline
          displayEmpty
          value={nag ?? ""}
          onChange={(e) => setNag(e.target.value === "" ? null : Number(e.target.value))}
          renderValue={(v) => (v === "" ? "Keep reminding" : nagLabel(Number(v)))}
          SelectDisplayProps={{ "aria-label": "Keep reminding" }}
          sx={{ fontSize: 14 }}
        >
          <MenuItem value="">Off</MenuItem>
          {nagChoices(nag).map((m) => (
            <MenuItem key={m} value={m}>
              {nagLabel(m)}
            </MenuItem>
          ))}
        </Select>
      </Box>
      {nag !== null && <Typography sx={{ fontSize: 12, color: "text.secondary", pl: 6.5, pr: 1.5 }}>Repeats on Android</Typography>}
      <Box sx={{ display: "flex", justifyContent: "flex-end", gap: 1, p: 1 }}>
        <Button onClick={onClose}>Cancel</Button>
        <Button variant="contained" onClick={() => onDone(partsToWhen({ ymd, time }, tz), rule, nag)} sx={{ borderRadius: 5, boxShadow: "none" }}>
          Done
        </Button>
      </Box>
      <RepeatDialog
        open={repeating}
        rule={rule}
        when={partsToWhen({ ymd, time }, tz)}
        now={now}
        tz={tz}
        onDone={async (r, w) => {
          const error = await checkRepeat?.(r, w);
          if (error !== undefined) return error;
          const p = whenToParts(w, now, tz);
          setRule(r);
          setYmd(p.ymd);
          setTime(p.time);
          setRepeating(false);
        }}
        onRemove={() => {
          setRule(null);
          setRepeating(false);
        }}
        onClose={() => setRepeating(false)}
      />
    </Box>
  );
}
