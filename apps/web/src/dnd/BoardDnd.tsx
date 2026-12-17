import { useState, type ReactNode } from "react";
import { DndContext, PointerSensor, closestCenter, pointerWithin, useSensor, useSensors, type CollisionDetection, type DragEndEvent, type DragOverEvent, type DragStartEvent } from "@dnd-kit/core";
import { SortableContext, rectSortingStrategy } from "@dnd-kit/sortable";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { ListView } from "../core/generated/ListView";
import { listId } from "../lib/listKey";
import { flipDrop, flipDropSettled } from "../motion/useFlip";
import { viewsLoaded } from "../state/EngineProvider";
import { useRun } from "../state/useRun";
import { useSnack } from "../tasks/Snackbar";
import { DragStateContext, IDLE, type DragState } from "./DragState";
import { computeDrop, flatRows } from "./drop";

const cardSortId = (list: ListKey) => `card:${listId(list)}`;

/** Tasks are dropped on rows (or on the card, below its rows); cards only on cards. */
const collision: CollisionDetection = (args) => {
  const type = args.active.data.current?.type;
  const of = (t: string) => args.droppableContainers.filter((c) => c.data.current?.type === t);
  if (type === "card") return closestCenter({ ...args, droppableContainers: of("card") });
  const rows = pointerWithin({ ...args, droppableContainers: of("task") });
  return rows.length > 0 ? rows : pointerWithin({ ...args, droppableContainers: of("cardDrop") });
};

type Props = { views: ListView[]; lists: ListSummary[]; children: ReactNode };

/** Drag and drop for the board: tasks within and between cards, and the cards themselves. */
export function BoardDnd({ views, lists, children }: Props) {
  const run = useRun();
  const snack = useSnack();
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }));
  const [state, setState] = useState<DragState>(IDLE);

  const overCardOf = (e: DragOverEvent | DragEndEvent): string | null => {
    const d = e.over?.data.current;
    return d && (d.type === "task" || d.type === "cardDrop") ? (d.card as string) : null;
  };

  const onDragStart = (e: DragStartEvent) => {
    const d = e.active.data.current;
    if (!d) return;
    setState({ kind: d.type === "card" ? "card" : "task", activeId: String(e.active.id), fromCard: d.card as string, overCard: null });
  };

  const onDragOver = (e: DragOverEvent) => {
    const overCard = overCardOf(e);
    setState((s) => (s.overCard === overCard ? s : { ...s, overCard }));
  };

  const onDragEnd = async (e: DragEndEvent) => {
    flipDrop(); // before the drop is drawn
    setState(IDLE);
    try {
      await drop(e);
    } finally {
      // Rows the move didn't change (or a failed one) slide to their places, once its views have been drawn.
      void viewsLoaded().then(() => setTimeout(flipDropSettled));
    }
  };

  const drop = async (e: DragEndEvent) => {
    const { active, over } = e;
    const a = active.data.current;
    const o = over?.data.current;
    if (!a || !o) return;
    if (a.type === "card") {
      if (o.type !== "card" || active.id === over?.id) return;
      const to = lists.findIndex((l) => listId(l.key) === o.card);
      if (to >= 0) await run({ MoveList: { list: a.key as ListKey, to_index: to } });
      return;
    }
    const target = views.find((v) => listId(v.list.key) === o.card);
    if (!target) return;
    const pointerY = (e.activatorEvent as PointerEvent).clientY + e.delta.y;
    const sameCard = o.card === a.card;
    const to = computeDrop({
      rows: flatRows(target.open),
      activeId: String(active.id),
      activeDepth: a.depth as 0 | 1,
      list: target.list.key,
      overId: o.type === "task" ? String(over?.id) : null,
      sameCard,
      below: !!over && pointerY > over.rect.top + over.rect.height / 2,
      dx: e.delta.x,
    });
    if (!to) return;
    const out = await run({ MoveTask: { id: String(active.id), to } });
    if (out !== undefined && !sameCard) snack(`Task moved to ${target.list.name}`, { undo: true });
  };

  return (
    <DndContext sensors={sensors} collisionDetection={collision} onDragStart={onDragStart} onDragOver={onDragOver} onDragEnd={(e) => void onDragEnd(e)} onDragCancel={() => setState(IDLE)}>
      <SortableContext items={views.map((v) => cardSortId(v.list.key))} strategy={rectSortingStrategy}>
        <DragStateContext value={state}>{children}</DragStateContext>
      </SortableContext>
    </DndContext>
  );
}
