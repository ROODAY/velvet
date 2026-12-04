import { useState } from "react";
import { Autocomplete, TextField } from "@mui/material";
import { HALF_HOUR_LABELS, formatClock, parseClock, type Clock } from "../lib/clock";

type Props = {
  value: Clock | null;
  onChange(v: Clock | null): void;
  label?: string;
  placeholder?: string;
  /** Allow clearing to "no time". */
  clearable?: boolean;
  autoFocus?: boolean;
};

/** A 30-minute-step dropdown that also accepts typed times ("6pm", "18:30"). */
export function TimeField({ value, onChange, label = "Time", placeholder, clearable = false, autoFocus }: Props) {
  const shown = value ? formatClock(value) : "";
  const [text, setText] = useState(shown);
  const [prev, setPrev] = useState(shown);
  if (prev !== shown) {
    // The value changed from outside (or by a commit): show it.
    setPrev(shown);
    setText(shown);
  }

  const commit = (raw: string) => {
    const t = raw.trim();
    if (t === "" && clearable) return onChange(null);
    const parsed = parseClock(t);
    if (parsed) {
      onChange(parsed);
      setText(formatClock(parsed));
    } else setText(shown); // not a time: back to the current value
  };

  return (
    <Autocomplete
      freeSolo
      disableClearable
      options={HALF_HOUR_LABELS}
      inputValue={text}
      onInputChange={(_e, v, reason) => {
        if (reason !== "reset") setText(v);
      }}
      filterOptions={(o) => o}
      onChange={(_e, v) => commit(v)}
      onBlur={() => commit(text)}
      size="small"
      sx={{ minWidth: 130 }}
      renderInput={(params) => (
        <TextField
          {...params}
          label={placeholder ? undefined : label}
          placeholder={placeholder}
          autoFocus={autoFocus}
          slotProps={{ ...params.slotProps, htmlInput: { ...params.slotProps.htmlInput, "aria-label": label } }}
        />
      )}
    />
  );
}
