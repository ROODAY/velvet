import { useState } from "react";
import { Button, Popover } from "@mui/material";
import { Calendar } from "./calendar";
import { MONTH_NAMES } from "../lib/repeat";

/** "December 3", with the year when it is not `thisYear`. */
export function dateText(ymd: string, thisYear: number): string {
  const [y, m, d] = ymd.split("-").map(Number);
  return `${MONTH_NAMES[m - 1]} ${d}${y === thisYear ? "" : `, ${y}`}`;
}

type Props = { value: string; onChange(ymd: string): void; thisYear: number; label: string; todayYmd: string };

/** A button showing a date that opens a calendar popover; picking a day selects it and closes. */
export function DateField({ value, onChange, thisYear, label, todayYmd }: Props) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  return (
    <>
      <Button aria-label={label} onClick={(e) => setAnchor(e.currentTarget)} variant="text" color="inherit" sx={(t) => ({ fontWeight: 400, minWidth: 110, height: 40, borderRadius: "4px", whiteSpace: "nowrap", bgcolor: t.custom.field, "&:hover": { bgcolor: t.custom.fieldHover } })}>
        {dateText(value, thisYear)}
      </Button>
      <Popover open={anchor !== null} anchorEl={anchor} onClose={() => setAnchor(null)} anchorOrigin={{ vertical: "bottom", horizontal: "left" }} slotProps={{ paper: { sx: { maxHeight: "calc(100% - 32px)" } } }}>
        <Calendar
          value={value}
          defaultYmd={todayYmd}
          onChange={(ymd) => {
            onChange(ymd);
            setAnchor(null);
          }}
        />
      </Popover>
    </>
  );
}
