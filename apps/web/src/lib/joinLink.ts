/** The link (and QR payload) that joins another device: `prio://join?server=<url-encoded>&key=<key>`. */
export function buildJoinLink(server: string, key: string): string {
  return `prio://join?server=${encodeURIComponent(server)}&key=${key}`;
}

/** The server URL inside a `prio1:` key (URL-safe base64 of JSON with `u`), or null if it cannot be read. For the fill-in only; the worker validates keys. */
function keyServerUrl(key: string): string | null {
  try {
    const b64 = key.replace(/^prio1:/, "").replace(/-/g, "+").replace(/_/g, "/");
    const json = new TextDecoder().decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
    const u = (JSON.parse(json) as { u?: unknown }).u;
    return typeof u === "string" ? u : null;
  } catch {
    return null;
  }
}

/**
 * What was pasted into the key field: a `prio://join` link or a bare `prio1:` key (whose URL is read for the server fill-in).
 * Whitespace anywhere is dropped (keys and links hold none). Null for anything else; the worker reports what is wrong with a key.
 */
export function parseJoinInput(text: string): { server: string | null; key: string } | null {
  const t = text.replace(/\s+/g, "");
  if (t.startsWith("prio1:")) return { server: keyServerUrl(t), key: t };
  if (!t.startsWith("prio://")) return null;
  let url: URL;
  try {
    url = new URL(t);
  } catch {
    return null;
  }
  if (url.hostname !== "join" || (url.pathname !== "" && url.pathname !== "/")) return null;
  const key = url.searchParams.get("key");
  if (!key) return null;
  return { server: url.searchParams.get("server") || null, key };
}

/** This site's own sync endpoint: the default server, and the one new keys are created on. */
export const ownSyncUrl = (origin: string): string => `${origin}/sync`;

/**
 * The warning for a server this site can't reach (the CSP allows `connect-src 'self'` only); null for a server at this
 * site's own address, or for text that isn't a URL yet (the worker reports that).
 */
export function foreignKeyWarning(server: string | null, origin: string): string | null {
  const s = server?.trim().replace(/\/+$/, "") ?? "";
  if (s === "") return null;
  let at: string;
  try {
    at = new URL(s).origin;
  } catch {
    return null;
  }
  if (at === origin) return null;
  return `This site can't reach ${s}. It can only sync with a server at its own address.`;
}
