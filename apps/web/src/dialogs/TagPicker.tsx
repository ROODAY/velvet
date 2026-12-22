import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { Box, Button, Checkbox, Divider, InputBase, Popover, Typography } from "@mui/material";
import type { TagSummary } from "../core/generated/TagSummary";
import type { EngineClient } from "../engine/client";
import { Icon } from "../app/Icon";
import { errorText } from "../lib/errorText";
import { pickerTags, typedTag } from "../lib/tags";
import { useEngine, useView } from "../state/EngineProvider";

type Props = {
  anchorEl: HTMLElement | null;
  /** The tags ticked. */
  tags: string[];
  /** The task's as saved: listed without a tick too. */
  own: string[];
  onToggle(tag: string, on: boolean): void;
  onEditTags(): void;
  onClose(): void;
  onClosed?(): void;
};

/** A task's tags: a search box, and the tags to tick, several before closing. What is typed can become a new tag. */
export function TagPicker({ anchorEl, onClosed, ...rest }: Props) {
  return (
    <Popover
      open={anchorEl !== null}
      anchorEl={anchorEl}
      onClose={rest.onClose}
      anchorOrigin={{ vertical: "bottom", horizontal: "left" }}
      slotProps={{ transition: { onExited: onClosed }, paper: { sx: { maxHeight: "calc(100% - 32px)" } } }}
    >
      {/* Mounted per open, so each open starts with an empty box. */}
      <Body {...rest} />
    </Popover>
  );
}

/** The tags to offer. One that breaks the rules (from Taskwarrior) can stay on its tasks, but the core doesn't add it to another. */
async function fetchTags(c: EngineClient): Promise<TagSummary[]> {
  const all = await c.call<TagSummary[]>({ op: "tags" });
  const fine = await Promise.all(all.map(({ name }) => c.call<string>({ op: "checkTag", name }).then((to) => to === name, () => false)));
  return all.filter((_, i) => fine[i]);
}

const optionSx = { display: "flex", alignItems: "center", gap: 1.5, minHeight: 36, px: 2, fontSize: 14, cursor: "pointer", "&:hover, &[data-active]": { bgcolor: "action.hover" } } as const;
const nameSx = { minWidth: 0, overflowWrap: "anywhere" } as const;

function Body({ tags, own, onToggle, onEditTags, onClose }: Omit<Props, "anchorEl" | "onClosed">) {
  const engine = useEngine();
  const { data: all } = useView(fetchTags);
  const [text, setText] = useState("");
  const name = text.trimEnd(); // a space typed last isn't part of it
  /** Why the text can't be a tag, in the core's words; the last answer, until the next one. */
  const [refused, setRefused] = useState<string | null>(null);
  /** The option the arrow keys are on; null: Enter means the name typed. */
  const [at, setAt] = useState<number | null>(null);
  const [ownAtOpen] = useState(tags);
  const listId = useId();
  const list = useRef<HTMLElement | null>(null);

  // Unticked ones stay listed until the picker closes, even if no other task has them.
  const shown = pickerTags(all ?? [], [...own, ...ownAtOpen, ...tags], name);
  const canCreate = shown.create && refused === null;
  const count = shown.tags.length + (canCreate ? 1 : 0);
  const byItself = name === "" ? -1 : !shown.create ? 0 : canCreate ? shown.tags.length : -1;
  const active = at !== null && at < count ? at : byItself;

  const check = useCallback(async (name: string) => (engine ? engine.call<string>({ op: "checkTag", name }) : null), [engine]);
  useEffect(() => {
    if (!shown.create) return;
    let stale = false;
    check(name).then(
      () => !stale && setRefused(null),
      (e: unknown) => !stale && setRefused(errorText(e)),
    );
    return () => void (stale = true);
  }, [check, name, shown.create]);

  const type = (value: string) => {
    setText(typedTag(value));
    setAt(null);
  };
  const set = (tag: string, on: boolean) => {
    onToggle(tag, on);
    // The next one is typed from the start; without text, the arrow keys go on from here.
    if (text !== "") type("");
  };
  const create = async () => {
    try {
      const tag = await check(name);
      if (tag !== null) set(tag, true);
    } catch (e) {
      setRefused(errorText(e));
    }
  };
  const toggle = (tag: string) => set(tag, !tags.includes(tag));

  useEffect(() => {
    if (active >= 0) list.current?.querySelector("[data-active]")?.scrollIntoView({ block: "nearest" });
  }, [active, text]);

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (count > 0) setAt(e.key === "ArrowDown" ? (active + 1) % count : (Math.max(active, 0) - 1 + count) % count);
    } else if (e.key === "Enter") {
      e.preventDefault();
      // It never unticks, nor takes a tag that only resembles the name typed.
      if (active >= 0 && active < shown.tags.length) set(shown.tags[active]!, true);
      else if (name === "") onClose();
      else void create();
    } else if (e.key === " " && text === "" && active >= 0) {
      e.preventDefault(); // a name doesn't start with a space
      toggle(shown.tags[active]!);
    }
  };

  const optionProps = (i: number) => ({
    id: `${listId}-${i}`,
    role: "option",
    "data-active": i === active ? "" : undefined,
    onMouseDown: (e: { preventDefault(): void }) => e.preventDefault(), // the box keeps the focus
    onClick: () => (i < shown.tags.length ? toggle(shown.tags[i]!) : void create()),
  });

  return (
    <Box sx={{ width: 280, display: "flex", flexDirection: "column", maxHeight: 400 }} data-testid="tag-picker">
      <Box sx={{ display: "flex", alignItems: "center", gap: 1, px: 2, py: 1, color: "text.secondary" }}>
        <Icon name="search" size={20} />
        <InputBase
          autoFocus
          fullWidth
          value={text}
          onChange={(e) => type(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder="Search or create"
          inputProps={{
            role: "combobox",
            "aria-label": "Search tags",
            "aria-expanded": true,
            "aria-controls": listId,
            "aria-activedescendant": active >= 0 ? `${listId}-${active}` : undefined,
            spellCheck: false,
            autoComplete: "off",
            autoCapitalize: "none",
          }}
          sx={{ fontSize: 14 }}
        />
      </Box>
      <Divider />
      <Box ref={list} id={listId} role="listbox" aria-label="Tags" aria-multiselectable sx={{ flex: 1, minHeight: 0, overflowY: "auto", py: count > 0 ? 0.5 : 0 }}>
        {shown.tags.map((tag, i) => (
          <Box key={tag} {...optionProps(i)} aria-selected={tags.includes(tag)} sx={optionSx}>
            <Checkbox size="small" checked={tags.includes(tag)} tabIndex={-1} disableRipple sx={{ p: 0 }} slotProps={{ input: { "aria-hidden": true } }} />
            <Box component="span" sx={nameSx}>
              #{tag}
            </Box>
          </Box>
        ))}
        {canCreate && (
          <Box {...optionProps(shown.tags.length)} aria-selected={false} sx={optionSx}>
            <Icon name="add" size={20} />
            <Box component="span" sx={nameSx}>
              Create #{name}
            </Box>
          </Box>
        )}
      </Box>
      <Typography role="status" sx={{ fontSize: 13, color: "text.secondary", px: 2, py: text === "" ? (all && count === 0 ? 1.5 : 0) : shown.create && refused !== null ? 1.5 : 0 }}>
        {text === "" ? all && count === 0 && "No tags yet. Type a name to create one." : shown.create && refused}
      </Typography>
      <Divider />
      <Button onClick={onEditTags} sx={{ justifyContent: "flex-start", px: 2, py: 1, borderRadius: 0, color: "text.primary", fontWeight: 400 }} startIcon={<Icon name="edit" size={20} />}>
        Edit tags
      </Button>
    </Box>
  );
}
