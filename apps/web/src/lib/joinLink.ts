/** The link (and QR payload) that joins another device: `prio://join?server=<url-encoded>&key=<key>`. */
export function buildJoinLink(server: string, key: string): string {
  return `prio://join?server=${encodeURIComponent(server)}&key=${key}`;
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
