import { useCallback, useMemo, useRef, useState } from "react";
import type { ListKey } from "../core/generated/ListKey";
import type { ListSummary } from "../core/generated/ListSummary";
import type { ListView } from "../core/generated/ListView";
import type { MoveTo } from "../core/generated/MoveTo";
import { applyMove, inOrder, moveKey } from "../lib/moves";
import { arrivalOf, lastArrival, viewsLoaded } from "./EngineProvider";
import { useRun } from "./useRun";

type Move = { MoveTask: { id: string; to: MoveTo } } | { MoveList: { list: ListKey; to_index: number } };
type Pending = { key: number; move: Move; /** Once the core has made the move: the last view that arrived before its answer. Later ones show it. */ made: number | null };

export type RunMove = (move: Move) => Promise<unknown>;

/**
 * Shows a move at once, while the core makes it (it can be busy with a sync meanwhile). Takes the core's `views`, its
 * `lists` and the `order` of every list, and returns them with the moves still under way applied, and the function that makes one (it
 * resolves as `useRun`'s does). The core has the last word: once its answer has a move, or it refused it, that shows as
 * it is.
 */
export function useMoves(views: ListView[] | undefined, lists: ListSummary[], order: ListKey[]): { views: ListView[] | undefined; order: ListKey[]; move: RunMove } {
  const run = useRun();
  const [pending, setPending] = useState<Pending[]>([]);
  const nextKey = useRef(0);

  // In the same draw as the answer that has them (tasks and lists load apart), so that a move is never applied on top of
  // a later one. Only views that arrived after the core's answer: one from before it, drawn together with it, doesn't
  // have the move yet, and the row would jump back for a moment.
  const landed = (p: Pending) => {
    const data = "MoveTask" in p.move ? views : lists;
    return p.made !== null && data !== undefined && arrivalOf(data) > p.made;
  };
  if (pending.some(landed)) setPending(pending.filter((p) => !landed(p)));

  const move = useCallback<RunMove>(
    async (m) => {
      const key = nextKey.current++;
      setPending((ps) => [...ps, { key, move: m, made: null }]);
      const out = await run(m);
      if (out !== undefined) {
        const made = lastArrival();
        setPending((ps) => ps.map((p) => (p.key === key ? { ...p, made } : p)));
        // The views stay the same objects when the move changed nothing, and none arrive when loading them fails.
        await viewsLoaded();
      }
      setPending((ps) => ps.filter((p) => p.key !== key));
      return out;
    },
    [run],
  );

  const shownOrder = useMemo(() => pending.reduce((o, { move: m }) => ("MoveList" in m ? moveKey(o, m.MoveList.list, m.MoveList.to_index) : o), order), [pending, order]);
  const shown = useMemo(
    () => views && inOrder(pending.reduce((vs, { move: m }) => ("MoveTask" in m ? applyMove(vs, m.MoveTask.id, m.MoveTask.to) : vs), views), shownOrder),
    [views, pending, shownOrder],
  );
  return { views: shown, order: shownOrder, move };
}
