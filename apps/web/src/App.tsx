import type { EngineClient } from "./engine/client";
import type { ListView } from "./core/generated/ListView";
import { useEngineError, useSyncState, useView } from "./state/EngineProvider";

const fetchMyTasks = (c: EngineClient) => c.call<ListView>({ op: "listView", key: "MyTasks" });

export function App() {
  const { data, error } = useView(fetchMyTasks);
  const sync = useSyncState();
  const engineError = useEngineError();
  const failure = engineError ?? error;
  return (
    <main>
      <h1>My Tasks</h1>
      <p data-testid="sync-state">{sync.status}</p>
      {failure && <p role="alert">{failure.message}</p>}
      <ul>
        {data?.open.map((n) => (
          <li key={n.task.id} data-testid="task">
            {n.task.title}
          </li>
        ))}
      </ul>
    </main>
  );
}
