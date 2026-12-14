import { useSyncExternalStore } from "react";

/** The pages the server's emailed links open: `#/verify?token=…`, `#/reset?token=…`, `#/signup[?invite=…]`. */
export type HashRoute = { page: "verify" | "reset"; token: string } | { page: "signup"; invite: string | null };

/** The link page `hash` names; null for anything else (a verify or reset link without a token too). Extra parameters are ignored. */
export function parseHashRoute(hash: string): HashRoute | null {
  if (!hash.startsWith("#/")) return null;
  const rest = hash.slice(2);
  const q = rest.indexOf("?");
  const path = q === -1 ? rest : rest.slice(0, q);
  const params = new URLSearchParams(q === -1 ? "" : rest.slice(q + 1));
  switch (path) {
    case "verify":
    case "reset": {
      const token = params.get("token");
      return token ? { page: path, token } : null;
    }
    case "signup":
      return { page: "signup", invite: params.get("invite") || null };
    default:
      return null;
  }
}

const LEAVE_EVENT = "velvet:leave-hash";

function subscribe(cb: () => void): () => void {
  window.addEventListener("hashchange", cb);
  window.addEventListener(LEAVE_EVENT, cb);
  return () => {
    window.removeEventListener("hashchange", cb);
    window.removeEventListener(LEAVE_EVENT, cb);
  };
}

// The hash string is the snapshot (stable between changes); callers parse it.
const snapshot = () => location.hash;

/** The link page the URL names now, or null. */
export function useHashRoute(): HashRoute | null {
  return parseHashRoute(useSyncExternalStore(subscribe, snapshot));
}

/** Drops the hash from the URL (no new history entry) and tells {@link useHashRoute}. */
export function leaveHashRoute() {
  history.replaceState(history.state, "", location.pathname + location.search);
  window.dispatchEvent(new Event(LEAVE_EVENT));
}
