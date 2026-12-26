import { useLayoutEffect, useRef, useState } from "react";
import { Box, Button, Checkbox, Dialog, FormControlLabel, IconButton, InputBase, MenuItem, TextField, Typography } from "@mui/material";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { NewTask } from "../core/generated/NewTask";
import type { RepeatRule } from "../core/generated/RepeatRule";
import { Icon } from "../app/Icon";
import { listId } from "../lib/listKey";
import type { Clock } from "../lib/clock";
import { nextHalfHour, todayYmd } from "../lib/dateLabels";
import { presetLabel, presetOf, presetRule, repeatSummary, type Preset } from "../lib/repeat";
import { partsToWhen, whenToParts } from "../lib/whenParts";
import { useEngine } from "../state/EngineProvider";
import { NO_EDITS, draftsChanged, editorOpened } from "../tasks/openEditors";
import { useHideUndo } from "../tasks/Snackbar";
import { checkRepeat } from "./checkRepeat";
import { DateField } from "./DateField";
import { RepeatDialog } from "./RepeatDialog";
import { TimeField } from "./TimeField";
import { errorText } from "../lib/errorText";

type Props = { open: boolean; lists: ListSummary[]; now: Date; tz: string; onClose(): void };

export function CreateDialog(props: Props) {
  // Remount the body per open: fresh defaults (date, time, list) every time.
  return (
    <Dialog open={props.open} onClose={props.onClose} slotProps={{ paper: { sx: { width: 540, maxWidth: "100%", borderRadius: 3 } } }}>
      <Body {...props} />
    </Dialog>
  );
}

const PRESETS: Exclude<Preset, "none">[] = ["daily", "weekly", "monthly", "yearly"];

function Body({ open, lists, now, tz, onClose }: Props) {
  const engine = useEngine();
  const hideUndo = useHideUndo();
  const first = nextHalfHour(now, tz);
  const [title, setTitle] = useState("");
  const [ymd, setYmd] = useState(first.ymd);
  const [time, setTime] = useState<Clock | null>({ h: first.h, min: first.min });
  const [allDay, setAllDay] = useState(false);
  // `custom` holds a rule chosen in the repeat dialog that is not one of the presets.
  const [preset, setPreset] = useState<Preset | "custom">("none");
  const [custom, setCustom] = useState<RepeatRule | null>(null);
  const [customOpen, setCustomOpen] = useState(false);
  const [details, setDetails] = useState("");
  const [list, setList] = useState<ListKey>("MyTasks");
  const [starred, setStarred] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const thisYear = Number(todayYmd(now, tz).slice(0, 4));

  const rule: RepeatRule | null = preset === "none" ? null : preset === "custom" ? custom : presetRule(preset, ymd);
  const canSave = title.trim() !== "" && (allDay || time !== null) && !busy;

  const taskAt = (at: Clock | null): NewTask => ({ list, parent: null, title: title.trim(), details, when: partsToWhen({ ymd, time: allDay ? null : at }, tz), deadline: null, starred, repeat: rule });

  // What is typed is kept when the page goes, as in the other editors. The id: a draft saved after its save adds nothing.
  const [id] = useState(() => crypto.randomUUID?.());
  const latest = useRef<NewTask>(null);
  useLayoutEffect(() => {
    latest.current = open ? taskAt(time) : null; // saved or closed, it is still there while it fades out
    draftsChanged();
  });
  useLayoutEffect(
    () =>
      editorOpened({
        leave: () => Promise.resolve(true), // it stays open
        draft: () => (id !== undefined && latest.current?.title ? { id, task: latest.current } : null),
        tagEdits: () => NO_EDITS,
        setTagEdits: () => undefined,
      }),
    [id],
  );

  // `typed`: the time just committed by Enter in the time field, which the state has not caught up with yet.
  const save = async (typed?: Clock | null) => {
    const at = typed === undefined ? time : typed;
    if (!(title.trim() !== "" && (allDay || at !== null)) || busy || !engine) return;
    setBusy(true);
    setError(null);
    hideUndo();
    try {
      await engine.call({ op: "exec", command: { AddTask: taskAt(at) }, taskId: id });
      hideUndo(); // again: the command before this one may have answered, and shown its button, since
      onClose();
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };

  return (
    <Box
      component="form"
      sx={{ p: 3, pt: 1.5, display: "flex", flexDirection: "column", gap: 2 }}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <Box sx={{ display: "flex", justifyContent: "flex-end" }}>
        <IconButton aria-label="Star task" aria-pressed={starred} onClick={() => setStarred(!starred)} size="small" sx={{ color: starred ? "primary.main" : undefined }}>
          <Icon name="star" fill={starred} size={20} />
        </IconButton>
        <IconButton aria-label="Close" onClick={onClose} size="small">
          <Icon name="close" size={20} />
        </IconButton>
      </Box>
      <InputBase
        autoFocus
        placeholder="Add title"
        value={title}
        onChange={(e) => setTitle(e.target.value.replace(/[\r\n]+/g, " "))}
        slotProps={{ input: { "aria-label": "Title" } }}
        sx={{ fontSize: 22, borderBottom: "2px solid", borderColor: "primary.main", pb: 0.25 }}
      />
      <Box sx={{ display: "flex", flexDirection: "column", gap: 1 }}>
        <Box sx={{ display: "flex", alignItems: "center", gap: 1.5 }}>
          <Icon name="schedule" size={20} />
          <DateField label="Date" value={ymd} onChange={setYmd} thisYear={thisYear} todayYmd={todayYmd(now, tz)} />
          {!allDay && <TimeField value={time} onChange={setTime} label="Time" onEnter={(t) => void save(t)} />}
        </Box>
        <FormControlLabel
          sx={{ ml: 4.5 }}
          control={<Checkbox size="small" checked={allDay} onChange={(e) => setAllDay(e.target.checked)} />}
          label={<Typography sx={{ fontSize: 14 }}>All day</Typography>}
        />
        <TextField
          select
          variant="filled"
          hiddenLabel
          size="small"
          value={preset}
          onChange={(e) => {
            if (e.target.value === "pick") setCustomOpen(true);
            else setPreset(e.target.value as Preset | "custom");
          }}
          slotProps={{ select: { SelectDisplayProps: { "aria-label": "Repeat" } } }}
          sx={{ ml: 4.5, width: 220 }}
        >
          <MenuItem value="none">{presetLabel("none", ymd)}</MenuItem>
          {PRESETS.map((p) => (
            <MenuItem key={p} value={p}>
              {presetLabel(p, ymd)}
            </MenuItem>
          ))}
          {custom && preset === "custom" && <MenuItem value="custom">{repeatSummary(custom)}</MenuItem>}
          <MenuItem value="pick">Custom…</MenuItem>
        </TextField>
      </Box>
      <Box sx={{ display: "flex", gap: 1.5 }}>
        <Box sx={{ mt: 1 }}>
          <Icon name="notes" size={20} />
        </Box>
        <TextField variant="filled" hiddenLabel multiline minRows={3} fullWidth placeholder="Add description" value={details} onChange={(e) => setDetails(e.target.value)} slotProps={{ htmlInput: { "aria-label": "Description" } }} />
      </Box>
      <Box sx={{ display: "flex", alignItems: "center", gap: 1.5 }}>
        <Icon name="list_alt" size={20} />
        <TextField
          select
          variant="filled"
          hiddenLabel
          size="small"
          value={listId(list)}
          onChange={(e) => {
            const l = lists.find((x) => listId(x.key) === e.target.value);
            if (l) setList(l.key);
          }}
          slotProps={{ select: { SelectDisplayProps: { "aria-label": "List" } } }}
          sx={{ width: 220 }}
        >
          {lists.map((l) => (
            <MenuItem key={listId(l.key)} value={listId(l.key)}>
              {l.name}
            </MenuItem>
          ))}
        </TextField>
      </Box>
      {error && (
        <Typography role="alert" color="error" sx={{ fontSize: 13 }}>
          {error}
        </Typography>
      )}
      <Box sx={{ display: "flex", justifyContent: "flex-end" }}>
        <Button type="submit" variant="contained" disabled={!canSave} sx={{ borderRadius: 5, boxShadow: "none" }}>
          Save
        </Button>
      </Box>
      <RepeatDialog
        open={customOpen}
        rule={rule}
        when={partsToWhen({ ymd, time: allDay ? null : time }, tz)}
        now={now}
        tz={tz}
        onDone={async (r, w) => {
          const error = await checkRepeat(engine, r, w, null); // a new reminder task has no deadline
          if (error !== undefined) return error; // shown in the repeat dialog, which stays open
          // The dialog's "Starts" and "Set time" edit this task's date and time.
          const p = whenToParts(w, now, tz);
          setYmd(p.ymd);
          setTime(p.time);
          setAllDay(p.time === null);
          setCustom(r);
          setPreset(presetOf(r, p.ymd) ?? "custom");
          setCustomOpen(false);
        }}
        onRemove={() => {
          setPreset("none");
          setCustomOpen(false);
        }}
        onClose={() => setCustomOpen(false)}
      />
    </Box>
  );
}
