/** The browser in a user agent string, by its first matching token (Edge's carries Chrome's and Safari's too). */
function browser(ua: string): string {
  if (ua.includes("Edg/")) return "Edge";
  if (ua.includes("Firefox/")) return "Firefox";
  if (ua.includes("Chrome/")) return "Chrome";
  if (ua.includes("Safari/")) return "Safari";
  return "a browser";
}

/** The system in a user agent string (Android's carries Linux, iOS's carries Mac OS X: they are tested first). */
function system(ua: string): string {
  if (ua.includes("Windows")) return "Windows";
  if (ua.includes("Android")) return "Android";
  if (/iPhone|iPad/.test(ua)) return "iOS";
  if (ua.includes("Mac OS X")) return "macOS";
  if (ua.includes("Linux")) return "Linux";
  return "an unknown system";
}

/** This browser's name on the account's device list: "Velvet web on <Browser>, <OS>", at most 100 characters. */
export function webDeviceName(userAgent: string): string {
  return `Velvet web on ${browser(userAgent)}, ${system(userAgent)}`.slice(0, 100);
}
