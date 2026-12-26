import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { Box, ButtonBase, IconButton, InputBase, MenuItem, Select, Typography } from "@mui/material";
import type { ListKey } from "../core/generated/ListKey";
import type { NewTask } from "../core/generated/NewTask";
import type { RepeatRule } from "../core/generated/RepeatRule";
import type { TaskItem } from "../core/generated/TaskItem";
import type { When } from "../core/generated/When";
import { Icon } from "../app/Icon";
import { addDays, todayYmd } from "../lib/dateLabels";
import { MOTION, reducedMotion } from "../lib/motion";
import { type ListName, listId } from "../lib/listKey";
import { PRIORITIES, isOwnPriority, priorityColour } from "../lib/priority";
import { sortTags } from "../lib/tags";
import type { EngineClient } from "../engine/client";
import { DateTimePicker } from "../dialogs/DateTimePicker";
import { EditTagsDialog } from "../dialogs/EditTagsDialog";
import { RepeatDialog } from "../dialogs/RepeatDialog";
import { TagPicker } from "../dialogs/TagPicker";
import { checkRepeat } from "../dialogs/checkRepeat";
import { useEngine, useView } from "../state/EngineProvider";
import { type Draft, editDraft } from "./drafts";
import { linkProps } from "./LinkLayer";
import { NO_EDITS, draftsChanged, editorOpened } from "./openEditors";
import { repeatBlocked } from "./repeatBlocked";
import { repeatLine } from "./repeatText";
import { DateChip, DeadlineChip } from "./DateChip";
import { TagChip } from "./TagChip";

/** How a save ends: close the editor, open a new one below (Enter while adding), or open a subtask editor (Ctrl+Alt+Enter). */
export type SaveHow = "close" | "chain" | "subtask";

/** `list` is the one chosen from `lists`, or null when the editor offers none. */
export type EditorValues = { title: string; details: string; when: When | null; deadline: string | null; repeat: RepeatRule | null; nag: number | null; list: ListKey | null; starred: boolean; priority: string | null; tags: string[] };

type Props = {
  /** The task being edited; absent when adding. */
  initial?: TaskItem;
  isSubtask: boolean;
  /** A new task starts starred (adding from Starred). */
  starred?: boolean;
  /** The lists to offer (editing a task, or adding from Starred), and the one chosen at first. */
  pick?: { lists: ListName[]; first: ListKey };
  /** The task has subtasks (open or completed), which stops it repeating. */
  hasSubtasks?: boolean;
  now: Date;
  tz: string;
  /** The task that saving `v` adds; absent when editing. */
  newTask?(v: EditorValues): NewTask;
  /**
   * `how` says what to open next. `base` holds the values the editor
   * opened with, so the caller can send only what the user changed. Resolves false when the save failed:
   * the editor then stays open with what was typed. After "chain" the caller opens the next editor at once and keeps
   * this one mounted until the save is done: it shows as a plain row meanwhile, and as the editor again if it failed.
   * `newId`: the id to add a new task with, so that a draft of it saved later adds nothing.
   */
  onSave(v: EditorValues, how: SaveHow, base: EditorValues, newId: string | undefined): Promise<boolean>;
  onCancel(): void;
};

const sameWhen = (a: When | null, b: When | null) => JSON.stringify(a) === JSON.stringify(b);

const quickChipSx = (selected: boolean, colour = "primary.main") =>
  ({
    height: 24,
    px: 1.25,
    borderRadius: 3,
    border: "1px solid",
    borderColor: selected ? colour : "divider",
    color: selected ? colour : "text.primary",
    fontSize: 12,
    fontWeight: 500,
  }) as const;

/** The Priority row's choices, by their stored values. One of the user's own is added while the task has it. */
const PRIORITY_CHOICES: [string | null, string][] = [[null, "None"], ...[...PRIORITIES].reverse()];

const circleSx = { width: 20, height: 20, mt: 0.25, borderRadius: "50%", border: "2px solid", borderColor: "text.secondary", flexShrink: 0, boxSizing: "border-box" } as const;

/** Inline editor for adding or editing a task: Enter, Shift+Enter, Escape and a click outside all save and leave edit mode (an empty title is discarded). */
export function TaskEditor({ initial, isSubtask, starred = false, pick, hasSubtasks = false, now, tz, newTask, onSave, onCancel }: Props) {
  // The values at open: a snapshot, so a change that arrives by sync while editing is not mistaken for the user's edit.
  const [opened] = useState<Omit<EditorValues, "tags">>(() => ({
    title: initial?.title ?? "",
    details: initial?.details ?? "",
    when: initial?.when ?? null,
    deadline: initial?.deadline ?? null,
    repeat: initial?.repeat ?? null,
    nag: initial?.nag ?? null,
    list: pick?.first ?? null,
    starred: initial?.starred ?? starred,
    priority: initial?.priority ?? null,
  }));
  const [draft, setDraft] = useState(opened);
  // The tags are the task's as they are now (asked for here: a row kept while it is edited, its task not found any more,
  // has old ones), with what the user added and removed over them. So one renamed, deleted or changed elsewhere, or an
  // Undo of that, is neither shown nor written back.
  const id = initial?.id;
  const { data: task } = useView(useCallback(async (c: EngineClient) => (id === undefined ? null : c.call<TaskItem | null>({ op: "task", taskId: id })), [id]));
  const taskTags = task?.tags ?? initial?.tags ?? [];
  const [tagEdits, setTagEdits] = useState(NO_EDITS);
  const base: EditorValues = { ...opened, tags: taskTags };
  const values: EditorValues = { ...draft, tags: sortTags([...new Set([...taskTags, ...tagEdits.added])].filter((t) => !tagEdits.removed.includes(t))) };
  const engine = useEngine();
  const [saving, setSaving] = useState<SaveHow | null>(null);
  const busy = saving !== null;
  const [pickerAt, setPickerAt] = useState<HTMLElement | null>(null);
  const [repeatOpen, setRepeatOpen] = useState(false);
  const [tagsAt, setTagsAt] = useState<HTMLElement | null>(null);
  const [editTags, setEditTags] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const outer = useRef<HTMLDivElement>(null);
  const slide = useRef<Animation | null>(null);
  const titleInput = useRef<HTMLTextAreaElement>(null);
  const finished = useRef(false);
  /** The last save (false: it failed), or that there was nothing to save. */
  const saved = useRef(Promise.resolve(true));
  /** Its last save went through. */
  const isSaved = useRef(false);
  const newId = useRef<string>(undefined);
  // No randomUUID on a page served without HTTPS.
  const idOfNew = () => (newId.current ??= crypto.randomUUID?.());

  // The document listener is installed once, so it reads the latest state and callbacks via a ref.
  const latest = useRef({ values, base, tagEdits, newTask, onSave, onCancel });
  // A layout effect: a passive one can lag a frame behind, and a fast Enter after typing would save the old text.
  useLayoutEffect(() => {
    latest.current = { values, base, tagEdits, newTask, onSave, onCancel };
    draftsChanged();
  });

  const finish = (how: SaveHow) => {
    if (finished.current) return;
    const { values: v, base, onSave: save, onCancel: cancel } = latest.current;
    const title = v.title.trim();
    if (title === "") {
      if (how !== "close") return; // Enter on an empty title does nothing
      finished.current = true;
      saved.current = Promise.resolve(true);
      cancel();
      return;
    }
    finished.current = true;
    setSaving(how);
    saved.current = save({ ...v, title }, how, base, initial ? undefined : idOfNew()).then((ok) => {
      isSaved.current = ok;
      if (ok) draftsChanged(true);
      else finished.current = false; // keep the editor and the typed text
      setSaving(null);
      return ok;
    });
  };

  // A save under way counts: the page can go before the worker has done it.
  const unsaved = (): Draft | null => {
    const { values, base, newTask } = latest.current;
    const v = { ...values, title: values.title.trim() };
    if (v.title === "" || isSaved.current) return null;
    if (initial) return editDraft(initial.id, v, base);
    const id = idOfNew();
    return newTask && id !== undefined ? { id, task: newTask(v) } : null;
  };

  // The editor opens with a height slide (the rows below follow). Input doesn't wait for it: the field has focus at once.
  // `clip`, not `hidden`, so focusing the field can't scroll the box.
  useLayoutEffect(() => {
    const el = outer.current;
    if (!el || reducedMotion()) return;
    el.style.overflow = "clip";
    const anim = el.animate([{ height: "0px" }, { height: `${el.offsetHeight}px` }], { duration: MOTION.editor, easing: MOTION.editorEase });
    const done = () => (el.style.overflow = "");
    anim.onfinish = done;
    anim.oncancel = done;
    slide.current = anim;
    return () => anim.cancel();
  }, []);
  // The saving row has a height of its own: a slide still going on (Enter pressed early) ends at once.
  useLayoutEffect(() => {
    if (saving === "chain") slide.current?.cancel();
  }, [saving]);

  // A layout effect so the field has focus as soon as the editor shows (typing right after a shortcut must not be lost).
  useLayoutEffect(() => {
    const el = titleInput.current;
    el?.focus();
    if (initial) el?.select();
    // Clicks outside save. Capture phase, so this runs before the clicked element's own handler
    // (e.g. another row opening its editor). Popovers and dialogs opened from the editor render in
    // portals and are not "outside". A press that starts inside and ends elsewhere (a select inside a
    // dialog opens a backdrop under the pointer; the click then lands on a common ancestor) is not outside either.
    // The time list is an Autocomplete popper in its own portal, outside the picker's popover.
    const isInside = (target: Element | null) =>
      !target || !!box.current?.contains(target) || !!target.closest(".MuiPopover-root, .MuiModal-root, .MuiAutocomplete-popper, [data-keep-editor]");
    let pressedInside = false;
    const onDown = (e: PointerEvent) => {
      pressedInside = isInside(e.target as Element | null);
    };
    const onClick = (e: MouseEvent) => {
      const wasInside = pressedInside;
      pressedInside = false;
      if (wasInside || isInside(e.target as Element | null)) return;
      finish("close");
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("click", onClick, true);
    const closed = editorOpened({
      leave: () => {
        finish("close"); // does nothing while it saves
        return saved.current;
      },
      draft: unsaved,
      tagEdits: () => latest.current.tagEdits,
      setTagEdits,
    });
    return () => {
      closed();
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("click", onClick, true);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- mount only; `finish` and `unsaved` read refs
  }, []);

  // Without a date there is nothing to keep reminding of.
  const set = (patch: Partial<typeof opened>) => setDraft((v) => ({ ...v, ...patch, ...(patch.when === null ? { nag: null } : {}) }));
  const setTag = (tag: string, on: boolean) => {
    const has = taskTags.includes(tag);
    setTagEdits(({ added, removed }) => {
      const others = { added: added.filter((t) => t !== tag), removed: removed.filter((t) => t !== tag) };
      if (on === has) return others;
      return on ? { ...others, added: [...others.added, tag] } : { ...others, removed: [...others.removed, tag] };
    });
  };
  const today = todayYmd(now, tz);
  const tomorrow = addDays(today, 1);
  const todayWhen: When = { AllDay: today };
  const tomorrowWhen: When = { AllDay: tomorrow };
  const quick = (w: When) => {
    set({ when: sameWhen(values.when, w) ? null : w });
    titleInput.current?.focus(); // so Enter still saves
  };
  const textLine = initial ? repeatLine(initial) : null;
  // The saved repeat, not the draft. A repeat Velvet can't edit blocks adding its own, with the line as the reason.
  const blocked = textLine ?? repeatBlocked({ isSubtask, hasSubtasks, deadline: values.deadline, repeating: base.repeat !== null });
  // Links work in an opened task, not in one being added.
  const titleLinks = linkProps(values.title, initial !== undefined);
  const detailsLinks = linkProps(values.details, initial !== undefined);
  const priorities = values.priority !== null && isOwnPriority(values.priority) ? [...PRIORITY_CHOICES, [values.priority, values.priority] as const] : PRIORITY_CHOICES;
  const customWhen = values.when !== null && !sameWhen(values.when, todayWhen) && !sameWhen(values.when, tomorrowWhen);

  // The outer box is the one that slides open.
  if (saving === "chain")
    return (
      <Box ref={outer}>
        {/* Drawn as the task's row will be (its padding, and the height its 30 px buttons give it), so nothing changes when the row takes its place: a save can wait seconds for a sync. */}
        <Box data-testid="saving-task" sx={{ display: "flex", gap: 1.5, pl: 2, pr: 1, py: 0.75, minHeight: 42, boxSizing: "border-box", ml: isSubtask ? 4.5 : 0 }}>
          <Box sx={circleSx} />
          <Typography sx={{ flex: 1, minWidth: 0, fontSize: 14, lineHeight: "20px", overflowWrap: "anywhere" }}>{values.title.trim()}</Typography>
        </Box>
      </Box>
    );

  return (
    <Box ref={outer}>
      <Box
        ref={box}
        data-testid="task-editor"
        sx={{ display: "flex", gap: 1.5, pl: 2, pr: 1.5, py: 1, bgcolor: "action.hover", ml: isSubtask ? 6.5 : 0 }}
        onKeyDown={(e) => {
          // Escape is "Exit edit mode", same as Shift+Enter: it saves (an empty draft is discarded).
          // Escape in a picker or dialog (rendered in a portal) is not for the editor.
          if (e.key === "Escape" && box.current?.contains(e.target as Node)) {
            e.preventDefault();
            finish("close");
          }
        }}
      >
        <Box sx={circleSx} />
        <Box sx={{ flex: 1, minWidth: 0 }}>
          <InputBase
            multiline
            fullWidth
            value={values.title}
            // The title is a single line: Enter saves, Shift+Enter inserts nothing, pasted line breaks become spaces.
            // (Escape, handled on the editor box, saves too.)
            onChange={(e) => set({ title: e.target.value.replace(/[\r\n]+/g, " ") })}
            inputRef={titleInput}
            placeholder="Title"
            readOnly={busy}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                // Shift+Enter leaves edit mode (saving); Ctrl+Alt+Enter continues with a subtask.
                finish(e.shiftKey ? "close" : e.ctrlKey && e.altKey ? "subtask" : initial === undefined ? "chain" : "close");
              }
            }}
            endAdornment={titleLinks.endAdornment}
            sx={[{ fontSize: 14, p: 0, "& textarea": { overflowWrap: "anywhere" } }, titleLinks.sx]}
          />
          <Box sx={{ display: "flex", alignItems: "flex-start", gap: 1, color: "text.secondary" }}>
            <Box sx={{ mt: 0.25 }}>
              <Icon name="notes" size={16} />
            </Box>
            <InputBase
              multiline
              fullWidth
              value={values.details}
              onChange={(e) => set({ details: e.target.value })}
              placeholder="Details"
              readOnly={busy}
              endAdornment={detailsLinks.endAdornment}
              sx={[{ fontSize: 12, p: 0, "& textarea": { overflowWrap: "anywhere" } }, detailsLinks.sx]}
            />
          </Box>
          <Box sx={{ display: "flex", alignItems: "center", flexWrap: "wrap", gap: 1, mt: 1 }}>
            <ButtonBase onClick={() => quick(todayWhen)} sx={quickChipSx(sameWhen(values.when, todayWhen))}>
              Today
            </ButtonBase>
            <ButtonBase onClick={() => quick(tomorrowWhen)} sx={quickChipSx(sameWhen(values.when, tomorrowWhen))}>
              Tomorrow
            </ButtonBase>
            <IconButton size="small" aria-label="Set date and time" onClick={(e) => setPickerAt(e.currentTarget)} sx={{ p: 0.5, border: "1px solid", borderColor: "divider" }}>
              <Icon name="schedule" size={16} />
            </IconButton>
            {(customWhen || values.repeat !== null || values.nag !== null) && values.when && (
              <DateChip when={values.when} overdue={initial?.overdue && sameWhen(values.when, base.when)} repeating={values.repeat !== null} nagging={values.nag !== null} now={now} tz={tz} onClear={() => set({ when: null, repeat: null })} />
            )}
            {values.deadline && <DeadlineChip deadline={values.deadline} now={now} tz={tz} onClear={() => set({ deadline: null })} />}
            {pick && values.list !== null && (
              <Select
                variant="standard"
                disableUnderline
                value={listId(values.list)}
                onChange={(e) => {
                  const l = pick.lists.find((x) => listId(x.key) === e.target.value);
                  if (l) set({ list: l.key });
                }}
                SelectDisplayProps={{ "aria-label": "List" }}
                MenuProps={{ disableRestoreFocus: true, slotProps: { transition: { onExited: () => titleInput.current?.focus() } } }} // so Enter still saves
                sx={{ height: 24, pl: 1.25, borderRadius: 3, border: "1px solid", borderColor: "divider", fontSize: 12, fontWeight: 500, maxWidth: 180, "& .MuiSelect-select": { py: 0 } }}
              >
                {pick.lists.map((l) => (
                  <MenuItem key={listId(l.key)} value={listId(l.key)}>
                    {l.name}
                  </MenuItem>
                ))}
              </Select>
            )}
            <Box sx={{ flex: 1 }} />
            <IconButton
              size="small"
              aria-label="Star task"
              aria-pressed={values.starred}
              onClick={() => {
                set({ starred: !values.starred });
                titleInput.current?.focus(); // so Enter still saves
              }}
              sx={{ p: 0.5, color: values.starred ? "primary.main" : undefined }}
            >
              <Icon name="star" fill={values.starred} size={18} />
            </IconButton>
            {textLine ? (
              // A repeat Velvet can't edit (Taskwarrior's `every monday`): a line instead of the editor control.
              <Typography variant="caption" color="text.secondary" data-testid="repeat-text">
                {textLine}
              </Typography>
            ) : (
              !isSubtask && (
                // A disabled button gets no pointer events, so the span shows the reason (MUI's pattern).
                <span title={blocked ?? undefined} style={{ display: "inline-flex" }}>
                  <IconButton size="small" aria-label="Repeat" disabled={blocked !== null} onClick={() => setRepeatOpen(true)} sx={{ p: 0.5 }}>
                    <Icon name="repeat" size={18} />
                  </IconButton>
                </span>
              )
            )}
          </Box>
          <Box role="group" aria-label="Priority" sx={{ display: "flex", alignItems: "center", flexWrap: "wrap", gap: 0.75, mt: 1, color: "text.secondary" }}>
            <Icon name="flag" size={16} />
            {priorities.map(([value, label]) => {
              const selected = values.priority === value;
              return (
                <ButtonBase
                  key={JSON.stringify(value)}
                  aria-pressed={selected}
                  onClick={() => {
                    set({ priority: value });
                    titleInput.current?.focus(); // so Enter still saves
                  }}
                  sx={(t) => ({ ...quickChipSx(selected, value === null ? undefined : (priorityColour(t.custom.priority, value) ?? "text.secondary")), px: 1, maxWidth: "100%" })}
                >
                  <Box component="span" sx={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {label}
                  </Box>
                </ButtonBase>
              );
            })}
          </Box>
          <Box role="group" aria-label="Tags" sx={{ display: "flex", alignItems: "center", flexWrap: "wrap", gap: 0.75, mt: 1, color: "text.secondary", borderColor: "divider" }}>
            <Icon name="tag" size={16} />
            {values.tags.map((t) => (
              <TagChip
                key={t}
                tag={t}
                onRemove={() => {
                  setTag(t, false);
                  titleInput.current?.focus(); // so Enter still saves
                }}
              />
            ))}
            <ButtonBase onClick={(e) => setTagsAt(e.currentTarget)} aria-haspopup="dialog" sx={{ ...quickChipSx(false), px: 1 }}>
              Add tags
            </ButtonBase>
          </Box>
        </Box>
        <TagPicker
          anchorEl={tagsAt}
          tags={values.tags}
          own={taskTags}
          onToggle={setTag}
          onEditTags={() => {
            setTagsAt(null);
            setEditTags(true);
          }}
          onClose={() => setTagsAt(null)}
          onClosed={() => {
            if (!editTags) titleInput.current?.focus(); // so Enter still saves
          }}
        />
        <EditTagsDialog open={editTags} onClose={() => setEditTags(false)} onClosed={() => titleInput.current?.focus()} />
        <DateTimePicker
          anchorEl={pickerAt}
          when={values.when}
          rule={values.repeat}
          nag={values.nag}
          repeatBlocked={blocked}
          checkRepeat={(rule, when) => checkRepeat(engine, rule, when, values.deadline)}
          now={now}
          tz={tz}
          onClose={() => setPickerAt(null)}
          onClosed={() => titleInput.current?.focus()} // so Enter still saves
          onDone={(when, repeat, nag) => {
            set({ when, repeat, nag });
            setPickerAt(null);
          }}
        />
        <RepeatDialog
          open={repeatOpen}
          rule={values.repeat}
          when={values.when}
          now={now}
          tz={tz}
          onClose={() => setRepeatOpen(false)}
          onClosed={() => titleInput.current?.focus()}
          onDone={async (repeat, when) => {
            // Ask the core whether this would save (nothing is written: the repeat stays a draft until the editor saves).
            const error = await checkRepeat(engine, repeat, when, values.deadline);
            if (error !== undefined) return error; // the dialog shows it and stays open
            set({ when, repeat });
            setRepeatOpen(false);
          }}
          onRemove={() => {
            set({ repeat: null });
            setRepeatOpen(false);
          }}
        />
      </Box>
    </Box>
  );
}
