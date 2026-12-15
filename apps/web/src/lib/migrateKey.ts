/**
 * One-time move of a localStorage value from its Prio-era key to its Velvet key: when `newKey` is absent and `oldKey`
 * is present the value is copied, then `oldKey` is removed (also when `newKey` already exists, so the old one never lingers).
 */
export function migrateStorageKey(newKey: string, oldKey: string, storage: Pick<Storage, "getItem" | "setItem" | "removeItem"> = localStorage): void {
  try {
    const old = storage.getItem(oldKey);
    if (old === null) return;
    if (storage.getItem(newKey) === null) storage.setItem(newKey, old);
    storage.removeItem(oldKey);
  } catch {
    // storage unavailable or full: the old key stays and the defaults apply
  }
}
