import { useEffect, useRef, useState } from "react";
import { Box, ButtonBase, IconButton, InputBase } from "@mui/material";
import type { TaskItem } from "../core/generated/TaskItem";
import type { When } from "../core/generated/When";
import { Icon } from "../app/Icon";
import { addDays, todayYmd } from "../lib/dateLabels";
import { DateChip, DeadlineChip } from "./DateChip";

export type EditorValues = { title: string; details: string; when: When | null; deadline: string | null };

type Props = {
  /** The task being edited; absent when adding. */
  initial?: TaskItem;
  isSubtask: boolean;
  now: Date;
  tz: string;
  /** `chain`: Enter while adding, so the caller opens a fresh editor. */
  onSave(v: EditorValues, chain: boolean): void;
  onCancel(): void;
};

const sameWhen = (a: When | null, b: When | null) => JSON.stringify(a) === JSON.stringify(b);

const quickChipSx = (selected: boolean) =>
  ({
    height: 24,
    px: 1.25,
    borderRadius: 3,
    border: "1px solid",
    borderColor: selected ? "primary.main" : "divider",
    color: selected ? "primary.main" : "text.primary",
    fontSize: 12,
    fontWeight: 500,
  }) as const;

/** Inline editor for adding or editing a task: saves on Enter or a click outside, cancels on Escape or an empty title. */
export function TaskEditor({ initial, isSubtask, now, tz, onSave, onCancel }: Props) {
  const [values, setValues] = useState<EditorValues>({
    title: initial?.title ?? "",
    details: initial?.details ?? "",
    when: initial?.when ?? null,
    deadline: initial?.deadline ?? null,
  });
  const box = useRef<HTMLDivElement>(null);
  const titleInput = useRef<HTMLTextAreaElement>(null);
  const finished = useRef(false);

  // The document listener is installed once, so it reads the latest state and callbacks via a ref.
  const latest = useRef({ values, onSave, onCancel });
  useEffect(() => {
    latest.current = { values, onSave, onCancel };
  });

  const finish = (chain: boolean) => {
    if (finished.current) return;
    const { values: v, onSave: save, onCancel: cancel } = latest.current;
    const title = v.title.trim();
    if (title === "") {
      if (chain) return; // Enter on an empty title does nothing
      finished.current = true;
      cancel();
      return;
    }
    finished.current = true;
    save({ ...v, title }, chain);
  };

  useEffect(() => {
    const el = titleInput.current;
    el?.focus();
    if (initial) el?.select();
    // Clicks outside save. Capture phase, so this runs before the clicked element's own handler
    // (e.g. another row opening its editor). Popovers and dialogs opened from the editor render in
    // portals and are not "outside".
    const onClick = (e: MouseEvent) => {
      const target = e.target as Element | null;
      if (!target || box.current?.contains(target)) return;
      if (target.closest(".MuiPopover-root, .MuiModal-root, [data-keep-editor]")) return;
      finish(false);
    };
    document.addEventListener("click", onClick, true);
    return () => document.removeEventListener("click", onClick, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- mount only; `finish` reads refs
  }, []);

  const set = (patch: Partial<EditorValues>) => setValues((v) => ({ ...v, ...patch }));
  const today = todayYmd(now, tz);
  const tomorrow = addDays(today, 1);
  const todayWhen: When = { AllDay: today };
  const tomorrowWhen: When = { AllDay: tomorrow };
  const quick = (w: When) => {
    set({ when: sameWhen(values.when, w) ? null : w });
    titleInput.current?.focus(); // so Enter still saves
  };
  const customWhen = values.when !== null && !sameWhen(values.when, todayWhen) && !sameWhen(values.when, tomorrowWhen);

  return (
    <Box
      ref={box}
      data-testid="task-editor"
      sx={{ display: "flex", gap: 1.5, pl: 2, pr: 1.5, py: 1, bgcolor: "action.hover", ml: isSubtask ? 6.5 : 0 }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          finished.current = true;
          onCancel();
        }
      }}
    >
      <Box sx={{ width: 20, height: 20, mt: 0.25, borderRadius: "50%", border: "2px solid", borderColor: "text.secondary", flexShrink: 0, boxSizing: "border-box" }} />
      <Box sx={{ flex: 1, minWidth: 0 }}>
        <InputBase
          multiline
          fullWidth
          value={values.title}
          onChange={(e) => set({ title: e.target.value })}
          inputRef={titleInput}
          placeholder="Title"
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              finish(initial === undefined);
            }
          }}
          sx={{ fontSize: 14, p: 0, "& textarea": { overflowWrap: "anywhere" } }}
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
            sx={{ fontSize: 12, p: 0, "& textarea": { overflowWrap: "anywhere" } }}
          />
        </Box>
        <Box sx={{ display: "flex", alignItems: "center", flexWrap: "wrap", gap: 1, mt: 1 }}>
          <ButtonBase onClick={() => quick(todayWhen)} sx={quickChipSx(sameWhen(values.when, todayWhen))}>
            Today
          </ButtonBase>
          <ButtonBase onClick={() => quick(tomorrowWhen)} sx={quickChipSx(sameWhen(values.when, tomorrowWhen))}>
            Tomorrow
          </ButtonBase>
          {/* Opens the date and time picker (wired in Task 8). */}
          <IconButton size="small" aria-label="Set date and time" sx={{ p: 0.5, border: "1px solid", borderColor: "divider" }}>
            <Icon name="schedule" size={16} />
          </IconButton>
          {customWhen && values.when && <DateChip when={values.when} repeating={initial?.repeat != null} now={now} tz={tz} onClear={() => set({ when: null })} />}
          {values.deadline && <DeadlineChip deadline={values.deadline} now={now} tz={tz} onClear={() => set({ deadline: null })} />}
          <Box sx={{ flex: 1 }} />
          {!isSubtask && (
            // Opens the repeat dialog (wired in Task 8).
            <IconButton size="small" aria-label="Repeat" sx={{ p: 0.5 }}>
              <Icon name="repeat" size={18} />
            </IconButton>
          )}
        </Box>
      </Box>
    </Box>
  );
}
