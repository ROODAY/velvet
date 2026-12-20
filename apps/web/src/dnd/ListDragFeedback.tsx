import { useState } from "react";
import { createPortal } from "react-dom";
import { useDndMonitor } from "@dnd-kit/core";
import { Box, Paper } from "@mui/material";
import { gapAt, gapPos, type Axis } from "./listDrop";

/**
 * Where the pointer is while a list is dragged, on the screen. Tracked here rather than from dnd-kit's delta, which also
 * counts the board's scrolling during the drag.
 */
const pointer = { x: 0, y: 0 };
const track = (e: PointerEvent) => {
  pointer.x = e.clientX;
  pointer.y = e.clientY;
};

const rects = (els: HTMLElement[]) => els.map((el) => el.getBoundingClientRect());

/** The gap among `els` (laid out along `axis`) that the pointer is in now: 0 before the first. */
export const pointerGap = (els: HTMLElement[], axis: Axis) => gapAt(rects(els), axis, axis === "x" ? pointer.x : pointer.y);

type Props = {
  /** The dragged list's name, or null for a drag that isn't one of these lists. */
  nameOf(data: Record<string, unknown> | undefined): string | null;
  /** The lists' boxes, in their order along `axis`. */
  boxes(): HTMLElement[];
  /** The area the line spans across. */
  bounds(): DOMRect | null;
  axis: Axis;
};

type Shown = { name: string; x: number; y: number; line: { left: number; top: number; width: number; height: number } | null };

/**
 * While a list is dragged, as Google Tasks shows it: a chip with its name under the pointer, and a line in the gap it
 * would land in. Inside a `DndContext`; the dragged list's own box stays where it is (faded, by its owner).
 */
export function ListDragFeedback({ nameOf, boxes, bounds, axis }: Props) {
  const [shown, setShown] = useState<Shown | null>(null);
  const update = (name: string) => {
    const els = boxes();
    const area = bounds();
    const at = gapPos(rects(els), axis, pointerGap(els, axis));
    const line = !area
      ? null
      : axis === "x"
        ? { left: at - 1, top: area.top, width: 2, height: area.height }
        : { left: area.left, top: at - 1, width: area.width, height: 2 };
    setShown({ name, x: pointer.x, y: pointer.y, line });
  };
  const end = () => {
    removeEventListener("pointermove", track, { capture: true });
    setShown(null);
  };
  useDndMonitor({
    onDragStart({ active, activatorEvent }) {
      const name = nameOf(active.data.current);
      if (name === null) return;
      if (activatorEvent instanceof MouseEvent) track(activatorEvent as PointerEvent);
      addEventListener("pointermove", track, { capture: true });
      update(name);
    },
    onDragMove({ active }) {
      const name = nameOf(active.data.current);
      if (name !== null) update(name);
    },
    onDragEnd: end,
    onDragCancel: end,
  });
  if (!shown) return null;
  return createPortal(
    <>
      {shown.line && <Box data-testid="list-drop-line" sx={{ position: "fixed", ...shown.line, bgcolor: "primary.main", pointerEvents: "none", zIndex: 1500 }} />}
      <Paper
        data-testid="list-drag-chip"
        elevation={8}
        sx={{ position: "fixed", left: shown.x, top: shown.y + 12, width: 300, maxWidth: "calc(100vw - 16px)", height: 48, px: 2, display: "flex", alignItems: "center", fontSize: 14, pointerEvents: "none", zIndex: 1500, borderRadius: 1 }}
      >
        <Box component="span" sx={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
          {shown.name}
        </Box>
      </Paper>
    </>,
    document.body,
  );
}
