import { getEngine } from "./engine/client";

/** Test-only access to the engine from Playwright. Never exposed in a production build without `?test=1`. */
export function installTestHook() {
  const enabled = import.meta.env.MODE !== "production" || new URLSearchParams(location.search).get("test") === "1";
  if (!enabled) return;
  getEngine().then(
    (e) => {
      window.__prio = {
        call: (req) => e.call(req),
        on: (cb) => e.on(cb),
        get syncState() {
          return e.syncState;
        },
      };
    },
    (e: unknown) => console.error("engine failed to start", e),
  );
}
