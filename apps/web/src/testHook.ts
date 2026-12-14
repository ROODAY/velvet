import { getEngine } from "./engine/client";

/** Test-only access to the engine from Playwright. Only exists in dev and in the e2e build (VITE_E2E=1); a normal production build never installs it, whatever the URL. */
export function installTestHook() {
  const enabled = import.meta.env.DEV || import.meta.env.VITE_E2E === "1";
  if (!enabled) return;
  getEngine().then(
    (e) => {
      window.__velvet = {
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
