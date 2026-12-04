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
  /**
   * Enter in the field: called with the time it commits, so the caller can act on it at once (submit a form)
   * without waiting for a re-render. Without it Enter just commits.
   */
  onEnter?(v: Clock | null): void;
};

/** A 30-minute-step dropdown that also accepts typed times ("6pm", "18:30"). */
export function TimeField({ value, onChange, label = "Time", placeholder, clearable = false, autoFocus, onEnter }: Props) {
  const shown = value ? formatClock(value) : "";
  const [text, setText] = useState(shown);
  const [prev, setPrev] = useState(shown);
  if (prev !== shown) {
    // The value changed from outside (or by a commit): show it.
    setPrev(shown);
    setText(shown);
  }

  /** Commits what was typed; returns the resulting value. */
  const commit = (raw: string): Clock | null => {
    const t = raw.trim();
    if (t === "" && clearable) {
      onChange(null);
      return null;
    }
    const parsed = parseClock(t);
    if (parsed) {
      onChange(parsed);
      setText(formatClock(parsed));
      return parsed;
    }
    setText(shown); // not a time: back to the current value
    return value;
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
      sx={{ minWidth: 130, flex: 1 }}
      renderInput={(params) => (
        <TextField
          {...params}
          variant="filled"
          hiddenLabel
          placeholder={placeholder ?? label}
          autoFocus={autoFocus}
          onKeyDown={(e) => {
            // Enter on a highlighted option is the dropdown's (it selects); otherwise it commits the typed text.
            if (!onEnter || e.key !== "Enter" || e.nativeEvent.isComposing || e.currentTarget.querySelector("[aria-activedescendant]")) return;
            e.preventDefault(); // no native form submit with a stale time
            (e as unknown as { defaultMuiPrevented: boolean }).defaultMuiPrevented = true;
            onEnter(commit(text));
          }}
          slotProps={{ ...params.slotProps, htmlInput: { ...params.slotProps.htmlInput, "aria-label": label } }}
        />
      )}
    />
  );
}
