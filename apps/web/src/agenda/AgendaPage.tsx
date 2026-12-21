import { useMemo } from "react";
import type { AgendaView } from "../core/generated/AgendaView";
import type { EngineClient } from "../engine/client";
import type { ListSummary } from "../core/generated/ListSummary";
import { localTz, todayYmd } from "../lib/dateLabels";
import { useView } from "../state/EngineProvider";
import { useStable } from "../state/useStable";
import { FlatCard } from "../tasks/FlatCard";
import { agendaEntries } from "./agendaEntries";

const fetchAgenda = (c: EngineClient) => c.call<AgendaView>({ op: "agenda" });

/**
 * Every open task with a date or a deadline, from every list, by day (as Google Calendar's Schedule view). One wide card,
 * like Starred; rows work as in a list, but nothing is added or dragged here. The core's next change (a new day, a
 * timed task's time passing) draws it again, as lists are.
 */
export function AgendaPage({ lists }: { lists: ListSummary[] }) {
  const { data } = useView(fetchAgenda);
  const names = useStable(lists.map(({ key, name }) => ({ key, name })));
  const entries = useMemo(() => (data ? agendaEntries(data) : []), [data]);
  const tz = localTz();
  if (!data) return null;
  return <FlatCard title="Agenda" entries={entries} lists={names} today={todayYmd(new Date(), tz)} tz={tz} />;
}
