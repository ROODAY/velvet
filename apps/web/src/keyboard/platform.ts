type Nav = { platform?: string; userAgentData?: { platform?: string } };

/** Whether the browser runs on macOS: `userAgentData`'s platform where the browser has it, else `navigator.platform`. */
export function isMac(nav: Nav | undefined = typeof navigator === "undefined" ? undefined : (navigator as Nav)): boolean {
  return /^mac/i.test(nav?.userAgentData?.platform || nav?.platform || "");
}

/**
 * Search's shortcut: Cmd+F on a Mac, where Ctrl+F in a text field is "cursor forward" and stays the field's; Ctrl+F
 * elsewhere, where Meta is the Windows key.
 */
export function isSearchKey(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">, mac = isMac()): boolean {
  if (e.altKey || e.shiftKey || e.key.toLowerCase() !== "f") return false;
  return mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

/** Search's shortcut as the shortcuts dialog and the search button's tooltip write it. */
export const searchKeys = (mac = isMac()): string => (mac ? "Cmd+F" : "Ctrl+F");
