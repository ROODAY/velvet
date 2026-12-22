import { Clear } from "./DateChip";
import "./chips.css";

/** One of a task's tags: grey, as the line it is on. The editor's can be removed. */
export function TagChip({ tag, onRemove }: { tag: string; onRemove?(): void }) {
  const text = (
    <span className={onRemove ? "velvet-chip-text" : "velvet-chip velvet-chip-text"} data-testid={onRemove ? undefined : "tag-chip"} role="img" aria-label={`Tag ${tag}`} title={tag.length > 30 ? tag : undefined}>
      #{tag}
    </span>
  );
  if (!onRemove) return text;
  return (
    <span className="velvet-chip" data-testid="tag-chip">
      {text}
      <Clear onClear={onRemove} label={`Remove tag ${tag}`} />
    </span>
  );
}
