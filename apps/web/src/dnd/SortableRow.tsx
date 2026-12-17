import { useRef, type ReactNode } from "react";
import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { Box } from "@mui/material";
import { useRestoreFocus } from "../keyboard/focus";

type Props = { id: string; card: string; depth: 0 | 1; /** Only in My order. */ draggable: boolean; children: ReactNode };

/** Makes a task row draggable (when the list is in My order) and droppable, and keeps its focus when it moves. */
export function SortableRow({ id, card, depth, draggable, children }: Props) {
  const { setNodeRef, transform, transition, listeners, isDragging, isOver } = useSortable({
    id,
    data: { type: "task", card, depth },
    disabled: { draggable: !draggable, droppable: false },
    // The rows' slides after a drop are `useFlip`'s (from where the drag left them); dnd-kit's own would add to them.
    animateLayoutChanges: () => false,
  });
  const el = useRef<HTMLElement | null>(null);
  // Here, not in the row: a row whose task didn't change isn't drawn again when it moves.
  useRestoreFocus(id, () => el.current?.querySelector<HTMLElement>("[data-focus-row]") ?? null);
  const setRef = (node: HTMLElement | null) => {
    el.current = node;
    setNodeRef(node);
  };
  return (
    <Box
      ref={setRef}
      {...(draggable ? listeners : {})}
      data-dragging={isDragging ? "" : undefined}
      data-drop-over={isOver ? "" : undefined}
      sx={(t) => ({
        transform: CSS.Transform.toString(transform),
        transition,
        position: "relative",
        zIndex: isDragging ? 2 : 0,
        ...(isDragging ? { bgcolor: t.custom.card, boxShadow: t.shadows[4], cursor: "grabbing" } : {}),
      })}
    >
      {children}
    </Box>
  );
}
