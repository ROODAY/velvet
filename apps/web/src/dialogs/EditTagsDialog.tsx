import { useState, type KeyboardEvent } from "react";
import { Box, Dialog, DialogContent, DialogTitle, IconButton, InputBase, Typography } from "@mui/material";
import type { TagSummary } from "../core/generated/TagSummary";
import type { EngineClient } from "../engine/client";
import { EngineError } from "../engine/rpc";
import { Icon } from "../app/Icon";
import { errorText } from "../lib/errorText";
import { typedTag } from "../lib/tags";
import { followTag } from "../search/search";
import { useEngine, useView } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { useHideUndo, useSnack } from "../tasks/Snackbar";
import { ConfirmDialog } from "./ConfirmDialog";

type Props = {
  open: boolean;
  onClose(): void;
  onClosed?(): void;
  /** A tag was renamed (merged too) to `to`, or deleted (null). */
  onChanged?(tag: string, to: string | null): void;
};

/** Every tag, to rename or delete on all its tasks at once (after Google Keep's "Edit labels"). */
export function EditTagsDialog({ open, onClosed, ...rest }: Props) {
  return (
    <Dialog
      open={open}
      onClose={rest.onClose}
      scroll="paper"
      aria-labelledby="edit-tags-title"
      slotProps={{ transition: { onExited: onClosed }, paper: { sx: { width: 400, maxWidth: "100%", borderRadius: 3 } } }}
    >
      <Body {...rest} />
    </Dialog>
  );
}

const fetchTags = (c: EngineClient) => c.call<TagSummary[]>({ op: "tags" });

function Body({ onClose, onChanged }: Omit<Props, "open" | "onClosed">) {
  const { data: tags } = useView(fetchTags);
  const run = useRun();
  const snack = useSnack();
  /** The tag whose name is being edited. */
  const [renaming, setRenaming] = useState<string | null>(null);
  const [merging, setMerging] = useState<{ tag: string; name: string } | null>(null);
  const [deleting, setDeleting] = useState<TagSummary | null>(null);

  const renamed = (tag: string, name: string, message: string) => {
    followTag(tag, name);
    onChanged?.(tag, name);
    setRenaming((r) => (r === tag ? null : r));
    snack(message, { undo: true });
  };

  return (
    <>
      <DialogTitle id="edit-tags-title" sx={{ display: "flex", alignItems: "center", fontSize: 20 }}>
        <Box component="span" sx={{ flex: 1 }}>
          Edit tags
        </Box>
        <IconButton aria-label="Close" onClick={onClose} size="small">
          <Icon name="close" size={20} />
        </IconButton>
      </DialogTitle>
      <DialogContent sx={{ px: 1.5 }}>
        {tags?.length === 0 && <Typography sx={{ px: 1.5, fontSize: 14, color: "text.secondary" }}>No tags yet. Add them to a task while editing it.</Typography>}
        <Box role="list" aria-label="Tags">
          {tags?.map((t) => (
            <Box key={t.name} role="listitem" data-testid="tag-row">
              {renaming === t.name ? (
                <NameField tag={t.name} onCancel={() => setRenaming(null)} onRenamed={(name) => renamed(t.name, name, `Renamed to #${name}`)} onExists={(name) => setMerging({ tag: t.name, name })} />
              ) : (
                <Box sx={{ display: "flex", alignItems: "center", gap: 0.5, minHeight: 40, pl: 1.5, borderRadius: 2, "&:hover": { bgcolor: "action.hover" } }}>
                  <Box component="span" sx={{ flex: 1, minWidth: 0, fontSize: 14, overflowWrap: "anywhere" }}>
                    #{t.name}
                  </Box>
                  <Box component="span" title={`${t.open_count} open ${t.open_count === 1 ? "task" : "tasks"}`} sx={{ px: 1, fontSize: 12, color: "text.secondary" }}>
                    {t.open_count}
                  </Box>
                  <IconButton size="small" aria-label={`Rename ${t.name}`} onClick={() => setRenaming(t.name)}>
                    <Icon name="edit" size={20} />
                  </IconButton>
                  <IconButton size="small" aria-label={`Delete ${t.name}`} onClick={() => setDeleting(t)}>
                    <Icon name="delete" size={20} />
                  </IconButton>
                </Box>
              )}
            </Box>
          ))}
        </Box>
      </DialogContent>
      <ConfirmDialog
        open={merging !== null}
        title={`Merge into #${merging?.name}?`}
        message={`Tasks with #${merging?.tag} get #${merging?.name} instead.`}
        confirmLabel="Merge"
        onClose={() => setMerging(null)}
        onConfirm={() => {
          const { tag, name } = merging!;
          setMerging(null);
          void run({ RenameTag: { tag, name, merge: true } }).then((out) => {
            if (out !== undefined) renamed(tag, name, `Merged into #${name}`);
          });
        }}
      />
      <ConfirmDialog
        open={deleting !== null}
        title={`Remove #${deleting?.name} from ${deleting?.total_count} ${deleting?.total_count === 1 ? "task" : "tasks"}?`}
        message="The tasks stay."
        confirmLabel="Remove"
        onClose={() => setDeleting(null)}
        onConfirm={() => {
          const { name } = deleting!;
          setDeleting(null);
          void run({ DeleteTag: { tag: name } }).then((out) => {
            if (out === undefined) return;
            followTag(name, null);
            onChanged?.(name, null);
            snack(`#${name} removed`, { undo: true });
          });
        }}
      />
    </>
  );
}

/** A tag's row while its name is edited: Enter or the tick renames, Esc or the X leaves it. */
function NameField({ tag, onRenamed, onExists, onCancel }: { tag: string; onRenamed(name: string): void; /** Another tag has the name. */ onExists(name: string): void; onCancel(): void }) {
  const engine = useEngine();
  const hideUndo = useHideUndo();
  const [text, setText] = useState(tag);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submit = async () => {
    if (!engine || busy) return;
    if (text === tag) return onCancel();
    setBusy(true);
    let name = text;
    try {
      name = await engine.call<string>({ op: "checkTag", name: text });
      hideUndo();
      await engine.call({ op: "exec", command: { RenameTag: { tag, name, merge: false } } });
      hideUndo(); // again: the command before this one may have answered, and shown its button, since
      onRenamed(name);
    } catch (e) {
      if (e instanceof EngineError && e.kind === "duplicate_tag_name") onExists(name);
      else setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void submit();
    } else if (e.key === "Escape") {
      e.stopPropagation(); // not the dialog's
      onCancel();
    }
  };

  return (
    <Box>
      <Box sx={(t) => ({ display: "flex", alignItems: "center", gap: 0.5, minHeight: 40, pl: 1.5, borderRadius: 2, bgcolor: t.custom.field })}>
        <span aria-hidden>#</span>
        <InputBase
          autoFocus
          fullWidth
          value={text}
          onFocus={(e) => e.target.select()}
          onChange={(e) => {
            setText(typedTag(e.target.value));
            setError(null);
          }}
          onKeyDown={onKeyDown}
          inputProps={{ "aria-label": `New name for ${tag}`, "aria-invalid": error !== null, spellCheck: false, autoComplete: "off", autoCapitalize: "none" }}
          sx={{ fontSize: 14 }}
        />
        <IconButton size="small" aria-label="Save name" disabled={text === "" || busy} onClick={() => void submit()}>
          <Icon name="check" size={20} />
        </IconButton>
        <IconButton size="small" aria-label="Cancel renaming" onClick={onCancel}>
          <Icon name="close" size={20} />
        </IconButton>
      </Box>
      {error !== null && (
        <Typography role="alert" color="error" sx={{ px: 1.5, py: 0.5, fontSize: 12 }}>
          {error}
        </Typography>
      )}
    </Box>
  );
}
