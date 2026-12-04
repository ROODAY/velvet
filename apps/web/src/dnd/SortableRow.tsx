import type { ReactNode } from "react";
import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { Box } from "@mui/material";

type Props = { id: string; card: string; depth: 0 | 1; /** Only in My order. */ draggable: boolean; children: ReactNode };

/** Makes a task row draggable (when the list is in My order) and droppable. */
export function SortableRow({ id, card, depth, draggable, children }: Props) {
  const { setNodeRef, transform, transition, listeners, isDragging, isOver } = useSortable({
    id,
    data: { type: "task", card, depth },
    disabled: { draggable: !draggable, droppable: false },
  });
  return (
    <Box
      ref={setNodeRef}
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
