import { Box } from "@mui/material";
import { type Link, findLinks } from "../lib/links";

/** For the InputBase that holds a `LinkLayer`: the layer draws the text, so the textarea shows only its caret and selection. */
const underLayerSx = {
  "& textarea": { color: "transparent", WebkitTextFillColor: "transparent", caretColor: (t: { palette: { text: { primary: string } } }) => t.palette.text.primary },
  "& textarea::selection": { color: "transparent" },
} as const;

/**
 * A textarea can't hold links, so a field whose text has some gets this layer over it (as `endAdornment`, which gives it
 * the field's own font): the same text with real links. Only the links take clicks; anywhere else the click edits.
 */
function LinkLayer({ text, links }: { text: string; links: Link[] }) {
  const parts = [];
  let at = 0;
  for (const l of links) {
    if (l.start > at) parts.push(<span key={at} aria-hidden="true">{text.slice(at, l.start)}</span>);
    parts.push(
      <Box
        key={l.start}
        component="a"
        href={l.href}
        target="_blank"
        rel="noopener noreferrer"
        // The field keeps the focus, so typing and Enter go on working after a click.
        onMouseDown={(e) => e.preventDefault()}
        sx={{ color: "primary.main", textDecoration: "underline", pointerEvents: "auto", cursor: "pointer" }}
      >
        {text.slice(l.start, l.end)}
      </Box>,
    );
    at = l.end;
  }
  if (at < text.length) parts.push(<span key={at} aria-hidden="true">{text.slice(at)}</span>);
  return (
    <Box data-testid="link-layer" sx={{ position: "absolute", inset: 0, overflow: "hidden", pointerEvents: "none", whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>
      {parts}
    </Box>
  );
}

/** What an InputBase showing `text` needs for its links to work; nothing when it has none. */
export function linkProps(text: string, on: boolean) {
  const links = on ? findLinks(text) : [];
  return links.length === 0 ? { sx: {}, endAdornment: undefined } : { sx: underLayerSx, endAdornment: <LinkLayer text={text} links={links} /> };
}
