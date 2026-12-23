import { searchTag } from "../search/search";
import { Clear } from "./DateChip";
import "./chips.css";

/** One of a task's tags: grey, as the line it is on. A click opens search with it. The editor's can be removed. */
export function TagChip({ tag, onRemove }: { tag: string; onRemove?(): void }) {
  const text = (
    <button
      type="button"
      className={onRemove ? "velvet-chip-text" : "velvet-chip velvet-chip-text"} data-testid={onRemove ? undefined : "tag-chip"}
      aria-label={`Tag ${tag}`}
      title={tag.length > 30 ? tag : undefined}
      onClick={(e) => {
        e.stopPropagation(); // not the row's, which opens the editor
        searchTag(tag);
      }}
    >
      #{tag}
    </button>
  );
  if (!onRemove) return text;
  return (
    <span className="velvet-chip" data-testid="tag-chip">
      {text}
      <Clear onClear={onRemove} label={`Remove tag ${tag}`} />
    </span>
  );
}
