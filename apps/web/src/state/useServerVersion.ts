import { useEffect, useState } from "react";
import type { AccountState, ServerInfo } from "../engine/rpc";
import { useEngine } from "./EngineProvider";

/**
 * The signed-in server's version; null when signed out or not known yet. Asked for when the app opens, each time the
 * page is shown again (a tab can stay open over a server update), and when `open` (Settings) turns true.
 */
export function useServerVersion(synced: boolean, open: boolean): string | null {
  const engine = useEngine();
  const [version, setVersion] = useState<string | null>(null);
  useEffect(() => {
    if (!engine || !synced) return;
    let stale = false;
    const ask = async () => {
      const account = await engine.call<AccountState>({ op: "account" });
      if (account === null) return;
      const info = await engine.call<ServerInfo>({ op: "serverInfo", server: account.server });
      if (!stale) setVersion(info.version);
    };
    // Offline: what was known stays.
    const onVisible = () => {
      if (document.visibilityState === "visible") ask().catch(() => {});
    };
    onVisible();
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      stale = true;
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [engine, synced, open]);
  return synced ? version : null;
}
