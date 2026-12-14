// Velvet starts with fresh IndexedDB databases. The databases of its earlier name, Prio, are deleted so that a
// sign-out wipe that was still pending under that name can't leave task data in the browser.
const LEGACY_DATABASES = ["prio", "prio-wipe-bak", "prio-settings"];

/** Fire and forget; every failure is ignored. */
export function deleteLegacyDatabases(idb: IDBFactory | undefined = globalThis.indexedDB): void {
  if (!idb) return;
  for (const name of LEGACY_DATABASES) {
    try {
      const req = idb.deleteDatabase(name);
      if (req) req.onerror = () => undefined;
    } catch {
      // Nothing to clean up, or the browser refused: either way the new databases don't depend on it.
    }
  }
}
