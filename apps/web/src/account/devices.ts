// The words and rules of Settings → Devices: setup-code countdown, token names, scopes, expiry, and the agent's settings.
import type { TokenExpiry } from "../engine/rpc";
import { fullDate } from "../lib/dateLabels";

export const PAIR_WARNING = "Anyone with this code can sign in as you and read your tasks for the next 10 minutes. Don't share it or screenshot it.";
export const PAIR_SCOPE = "A token with pair can set up devices, which is as strong as a device.";

/** A token's scopes, in the server's order, each with its line. `sync` is always included. */
export const SCOPES: { scope: string; line: string }[] = [
  { scope: "sync", line: "Sync tasks and register for push. Always included." },
  { scope: "account:read", line: "See the account and its devices and tokens." },
  { scope: "devices:write", line: "Sign out other devices and tokens." },
  { scope: "tokens:write", line: "Create tokens, with at most this token's own scopes." },
  { scope: "pair", line: PAIR_SCOPE },
  { scope: "taskwarrior", line: "Turn Allow Taskwarrior on or off." },
];

/** A token's scopes in `SCOPES`' order (any the web doesn't know last), comma-separated. */
export function scopesText(scopes: string[]): string {
  const rank = (x: string) => {
    const i = SCOPES.findIndex((s) => s.scope === x);
    return i === -1 ? SCOPES.length : i;
  };
  return [...scopes].sort((a, b) => rank(a) - rank(b)).join(", ");
}

/** "Expires in N minutes" for a setup code `leftMs` from expiring (rounded up), or null once it has expired. */
export function expiresInText(leftMs: number): string | null {
  if (leftMs <= 0) return null;
  const n = Math.ceil(leftMs / 60_000);
  return n === 1 ? "Expires in 1 minute" : `Expires in ${n} minutes`;
}

/** A token's name as the server takes it (trimmed, 1 to 100 characters), or null. */
export function tokenName(name: string): string | null {
  const n = name.trim();
  const len = [...n].length;
  return len >= 1 && len <= 100 ? n : null;
}

/** "Never expires" or "Expires Dec 11, 2026". */
export function tokenExpiryText(expiresMs: number | null, tz: string): string {
  return expiresMs === null ? "Never expires" : `Expires ${fullDate(expiresMs, tz)}`;
}

export type ExpiryChoice = "never" | "30" | "90" | "date";

/**
 * The expiry to ask for: a date (`YYYY-MM-DD`) expires as that day starts on this device's clock, and must be in the
 * future; null when it isn't.
 */
export function tokenExpiry(choice: ExpiryChoice, date: string, nowMs: number): TokenExpiry | null {
  if (choice === "never") return "never";
  if (choice === "30") return { days: 30 };
  if (choice === "90") return { days: 90 };
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (!m) return null;
  const at = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])).getTime();
  return Number.isNaN(at) || at <= nowMs ? null : { at_ms: at };
}

/** What an agent sets besides the key (as `prio token create` prints it), one `NAME=value` a line. */
export function agentEnv(r: { token: string; server: string; clientId: string; keyFormat: number }): string {
  return [`PRIO_SERVER=${r.server}`, `PRIO_TOKEN=${r.token}`, `PRIO_CLIENT_ID=${r.clientId}`, `PRIO_KEY_FORMAT=${r.keyFormat}`].join("\n");
}
