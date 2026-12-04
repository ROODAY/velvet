/** The server URL inside a `prio1:` key (URL-safe base64 of JSON with `u`), or null if it cannot be read. For display only; the worker validates keys. */
export function keyServerUrl(key: string): string | null {
  const body = key.trim().replace(/^prio1:/, "");
  try {
    const b64 = body.replace(/-/g, "+").replace(/_/g, "/");
    const json = new TextDecoder().decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)));
    const u = (JSON.parse(json) as { u?: unknown }).u;
    return typeof u === "string" ? u : null;
  } catch {
    return null;
  }
}

/** This site's own sync endpoint: the only server the CSP (`connect-src 'self'`) lets the app reach. */
export const ownSyncUrl = (origin: string): string => `${origin}/sync`;

/** The warning for a key whose server this site can't reach; null when the key uses this site's endpoint or the URL is unknown. */
export function foreignKeyWarning(url: string | null, origin: string): string | null {
  if (url === null || url.replace(/\/+$/, "") === ownSyncUrl(origin)) return null;
  return `This key syncs with ${url}, which this site can't reach.`;
}
