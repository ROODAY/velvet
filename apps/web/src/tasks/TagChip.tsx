import "./chips.css";

/** One of a task's tags: grey, as the line it is on. */
export function TagChip({ tag }: { tag: string }) {
  return (
    <span className="velvet-chip velvet-chip-text" data-testid="tag-chip" role="img" aria-label={`Tag ${tag}`} title={tag.length > 30 ? tag : undefined}>
      #{tag}
    </span>
  );
}
