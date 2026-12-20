import { useState, type ReactNode } from "react";
import { DndContext, PointerSensor, closestCenter, pointerWithin, useSensor, useSensors, type CollisionDetection, type DragEndEvent, type DragOverEvent, type DragStartEvent } from "@dnd-kit/core";
import { SortableContext, type SortingStrategy } from "@dnd-kit/sortable";
import type { ListKey } from "../core/generated/ListKey";
import type { ListView } from "../core/generated/ListView";
import { listId } from "../lib/listKey";
import { flipDrop } from "../motion/useFlip";
import type { RunMove } from "../state/useMoves";
import { useSnack } from "../tasks/Snackbar";
import { DragStateContext, IDLE, type DragState } from "./DragState";
import { computeDrop, flatRows } from "./drop";
import { ListDragFeedback, pointerGap } from "./ListDragFeedback";
import { listDropIndex } from "./listDrop";

const cardSortId = (list: ListKey) => `card:${listId(list)}`;

/** No card moves aside while one is dragged: a line shows where it would land (`ListDragFeedback`). */
const stay: SortingStrategy = () => null;
/** The cards on the board, in order. */
const cardEls = () => [...document.querySelectorAll<HTMLElement>("main [data-testid=list-card]")];
const boardRect = () => document.querySelector("main")?.getBoundingClientRect() ?? null;
const cardName = (d: Record<string, unknown> | undefined) => (d?.type === "card" ? String(d.name) : null);

/** Tasks are dropped on rows (or on the card, below its rows); cards only on cards. */
const collision: CollisionDetection = (args) => {
  const type = args.active.data.current?.type;
  const of = (t: string) => args.droppableContainers.filter((c) => c.data.current?.type === t);
  if (type === "card") return closestCenter({ ...args, droppableContainers: of("card") });
  const rows = pointerWithin({ ...args, droppableContainers: of("task") });
  return rows.length > 0 ? rows : pointerWithin({ ...args, droppableContainers: of("cardDrop") });
};

type Props = { views: ListView[]; /** Every list's key, as shown. */ order: ListKey[]; /** Makes a move and shows it at once, in the drop's own draw. */ move: RunMove; children: ReactNode };

/** Drag and drop for the board: tasks within and between cards, and the cards themselves. */
export function BoardDnd({ views, order, move, children }: Props) {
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

  const onDragEnd = (e: DragEndEvent) => {
    flipDrop(); // before the drop is drawn
    setState(IDLE);
    void drop(e);
  };

  const drop = async (e: DragEndEvent) => {
    const { active, over } = e;
    const a = active.data.current;
    const o = over?.data.current;
    if (a?.type === "card") {
      // Into the gap the line was in, wherever the pointer is.
      const to = listDropIndex(order, views.map((v) => v.list.key), a.key as ListKey, pointerGap(cardEls(), "x"));
      if (to !== null) await move({ MoveList: { list: a.key as ListKey, to_index: to } });
      return;
    }
    if (!a || !o) return;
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
      dx: sameCard ? e.delta.x : 0, // the way to another card says nothing about the depth
    });
    if (!to) return;
    const out = await move({ MoveTask: { id: String(active.id), to } });
    if (out !== undefined && !sameCard) snack(`Task moved to ${target.list.name}`, { undo: true });
  };

  return (
    <DndContext sensors={sensors} collisionDetection={collision} onDragStart={onDragStart} onDragOver={onDragOver} onDragEnd={onDragEnd} onDragCancel={() => setState(IDLE)}>
      <SortableContext items={views.map((v) => cardSortId(v.list.key))} strategy={stay}>
        <DragStateContext value={state}>{children}</DragStateContext>
      </SortableContext>
      <ListDragFeedback nameOf={cardName} boxes={cardEls} bounds={boardRect} axis="x" />
    </DndContext>
  );
}
