import { createContext, useContext } from "react";

export type DragState = {
  kind: "task" | "card" | null;
  activeId: string | null;
  /** The card the dragged task comes from, and the one the pointer is over. */
  fromCard: string | null;
  overCard: string | null;
};

export const IDLE: DragState = { kind: null, activeId: null, fromCard: null, overCard: null };

export const DragStateContext = createContext<DragState>(IDLE);

export const useDragState = () => useContext(DragStateContext);
