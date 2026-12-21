import type { AgendaView } from "../core/generated/AgendaView";
import { flatRow, type FlatEntry } from "../tasks/flatEntry";

/**
 * The agenda's rows: a heading per day (Past first, Today always), then its rows; Today with nothing says so. Each row
 * names its list, and a subtask its parent too.
 */
export function agendaEntries(view: AgendaView): FlatEntry[] {
  return view.days.flatMap((d) => {
    const heading = JSON.stringify(d.heading);
    return [
      { key: `day:${heading}`, estimate: 34, kind: "day" as const, heading: d.heading },
      ...(d.rows.length === 0 ? [{ key: `none:${heading}`, estimate: 36, kind: "note" as const, text: "Nothing today" }] : []),
      // A task can show twice, on its date and on its deadline's day: each row has a key of its own.
      ...d.rows.map((r) => flatRow(`${r.kind}:${r.task.id}:${r.day}`, r.task, r.parent_title === null ? r.list_name : `${r.list_name} · ${r.parent_title}`, r.kind === "Deadline")),
    ];
  });
}
