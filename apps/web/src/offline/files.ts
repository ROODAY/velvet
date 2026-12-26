/**
 * What the service worker stores of a build, given the names of its files: the scripts, styles, fonts and the engine.
 * Not the old font format, nor the password strength meter: large, and only for screens that need the server.
 */
export const offlineFiles = (names: string[]): string[] =>
  names
    .filter((n) => n.startsWith("assets/") && !n.endsWith(".woff") && !n.startsWith("assets/velvet_strength"))
    .map((n) => `/${n}`)
    .sort();
