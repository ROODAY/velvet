// Velvet's IndexedDB databases were Prio's (0.7 and earlier) under other names: `prio` (the TaskChampion replica),
// `prio-settings` (the worker's settings) and `prio-wipe-bak` (a sign-out wipe's backup, see the core's `idb_wipe`).
//
// At the worker's start, before the engine opens anything, each old database is copied to its new name: every object
// store with its key path, key generator and indexes, at the same version, and every record with its key. The copy is
// one IndexedDB transaction (a database that doesn't exist yet is created and filled in its upgrade transaction), and
// it is checked by counting each store's records. Only then is the old database deleted. A replica copied this way is
// the same replica: its unsynced operations stay unsynced, and the engine migrates the old data when it opens it.
//
// The old databases are deleted without a copy only when a sign-out wipe was pending under the old name (its backup
// carries the flag), so that the wipe still completes. A failure, a new database that already holds data, or an old
// tab that still has the old database open leaves the old database where it is.

const PRIO = "prio";
const PRIO_SETTINGS = "prio-settings";
const PRIO_WIPE_BAK = "prio-wipe-bak";
/** The flag store in Prio 0.7's wipe backup: a key in it means the wipe was pending. */
const PRIO_WIPE_FLAG = "prio_wipe_flag";

type IndexShape = { name: string; keyPath: string | string[]; unique: boolean; multiEntry: boolean };
type StoreDump = {
  name: string;
  keyPath: string | string[] | null;
  autoIncrement: boolean;
  indexes: IndexShape[];
  keys: IDBValidKey[];
  values: unknown[];
};
type Dump = { version: number; stores: StoreDump[] };

/** What became of one old database. */
export type MoveResult = "absent" | "moved" | "kept";

const done = <T>(req: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("IndexedDB request failed"));
  });

const finished = (tx: IDBTransaction) =>
  new Promise<void>((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error ?? new Error("IndexedDB transaction failed"));
    tx.onabort = () => reject(tx.error ?? new Error("IndexedDB transaction aborted"));
  });

const sameNames = (a: Iterable<string>, b: Iterable<string>) => [...a].sort().join("\n") === [...b].sort().join("\n");

/** The database `name` if it exists, else null (opening a missing one is aborted, so nothing is created). */
function openExisting(idb: IDBFactory, name: string): Promise<IDBDatabase | null> {
  return new Promise((resolve, reject) => {
    let missing = false;
    const req = idb.open(name);
    req.onupgradeneeded = () => {
      missing = true;
      req.transaction?.abort();
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = (e) => {
      if (missing) {
        e.preventDefault();
        resolve(null);
      } else reject(req.error ?? new Error(`cannot open ${name}`));
    };
  });
}

async function dump(db: IDBDatabase): Promise<Dump> {
  const names = [...db.objectStoreNames];
  const stores: StoreDump[] = [];
  if (names.length > 0) {
    const tx = db.transaction(names, "readonly");
    const end = finished(tx);
    const reads = names.map((name) => {
      const s = tx.objectStore(name);
      const indexes = [...s.indexNames].map((i) => {
        const ix = s.index(i);
        return { name: ix.name, keyPath: ix.keyPath, unique: ix.unique, multiEntry: ix.multiEntry };
      });
      return Promise.all([done(s.getAllKeys()), done(s.getAll())]).then(([keys, values]) =>
        stores.push({ name, keyPath: s.keyPath, autoIncrement: s.autoIncrement, indexes, keys, values }),
      );
    });
    await Promise.all([...reads, end]);
  }
  return { version: db.version, stores };
}

/** Puts every record of `data` into `tx`'s stores (with its key where the store has no key path). */
function fill(tx: IDBTransaction, data: Dump) {
  for (const s of data.stores) {
    const store = tx.objectStore(s.name);
    s.values.forEach((v, i) => (s.keyPath === null ? store.put(v, s.keys[i]) : store.put(v)));
  }
}

/** Whether `db` has exactly `data`'s stores, every one empty. */
async function emptyWithStores(db: IDBDatabase, data: Dump): Promise<boolean> {
  const names = [...db.objectStoreNames];
  if (!sameNames(names, data.stores.map((s) => s.name))) return false;
  if (names.length === 0) return true;
  const tx = db.transaction(names, "readonly");
  const counts = await Promise.all(names.map((n) => done(tx.objectStore(n).count())));
  return counts.every((c) => c === 0);
}

/** Copies `data` into `to`; false when `to` exists already holding something (or shaped otherwise), left alone. */
function copyInto(idb: IDBFactory, to: string, data: Dump): Promise<boolean> {
  return new Promise((resolve, reject) => {
    let created = false;
    let refused = false;
    const req = idb.open(to, data.version);
    req.onupgradeneeded = (e) => {
      const tx = req.transaction!;
      if (e.oldVersion !== 0) {
        // An older database of that name: not ours to change.
        refused = true;
        tx.abort();
        return;
      }
      created = true;
      const db = req.result;
      for (const s of data.stores) {
        const store = db.createObjectStore(s.name, { keyPath: s.keyPath, autoIncrement: s.autoIncrement });
        for (const ix of s.indexes) store.createIndex(ix.name, ix.keyPath, { unique: ix.unique, multiEntry: ix.multiEntry });
      }
      fill(tx, data);
    };
    req.onsuccess = () => {
      const db = req.result;
      if (created) {
        db.close();
        resolve(true);
        return;
      }
      // It exists at this version already (an engine opened it before): it is filled only while it is empty.
      emptyWithStores(db, data)
        .then(async (empty) => {
          if (empty && data.stores.length > 0) {
            const tx = db.transaction(
              data.stores.map((s) => s.name),
              "readwrite",
            );
            const end = finished(tx);
            fill(tx, data);
            await end;
          }
          return empty;
        })
        .finally(() => db.close())
        .then(resolve, reject);
    };
    req.onerror = (e) => {
      if (refused || req.error?.name === "VersionError") {
        e.preventDefault();
        resolve(false);
      } else reject(req.error ?? new Error(`cannot create ${to}`));
    };
  });
}

/** Whether `to` holds `data`'s stores, no other, with as many records in each. */
async function verify(idb: IDBFactory, to: string, data: Dump): Promise<boolean> {
  const db = await openExisting(idb, to);
  if (db === null) return false;
  try {
    const names = [...db.objectStoreNames];
    if (!sameNames(names, data.stores.map((s) => s.name))) return false;
    if (names.length === 0) return true;
    const tx = db.transaction(names, "readonly");
    const counts = await Promise.all(data.stores.map((s) => done(tx.objectStore(s.name).count())));
    return data.stores.every((s, i) => counts[i] === s.keys.length);
  } finally {
    db.close();
  }
}

/**
 * Whether another connection (an old Prio tab still open) holds `name`: a version change request is then blocked.
 * The request is aborted in its upgrade step, so the database never changes, also when that step runs later.
 */
function heldElsewhere(idb: IDBFactory, name: string, version: number): Promise<boolean> {
  return new Promise((resolve) => {
    const req = idb.open(name, version + 1);
    req.onblocked = () => resolve(true);
    req.onupgradeneeded = () => {
      req.transaction?.abort();
      resolve(false);
    };
    req.onsuccess = () => {
      req.result.close();
      resolve(true);
    };
    req.onerror = (e) => {
      e.preventDefault();
      resolve(false);
    };
  });
}

function deleteDb(idb: IDBFactory, name: string): Promise<void> {
  return new Promise((resolve) => {
    const req = idb.deleteDatabase(name);
    req.onsuccess = () => resolve();
    req.onerror = () => resolve();
    // It goes once the last connection closes.
    req.onblocked = () => resolve();
  });
}

/** Copies the old database `from` to `to`, checks the copy, then deletes `from` (see the top of this file). */
export async function moveDatabase(idb: IDBFactory, from: string, to: string): Promise<MoveResult> {
  const src = await openExisting(idb, from);
  if (src === null) return "absent";
  let data: Dump;
  try {
    data = await dump(src);
  } finally {
    src.close();
  }
  if (!(await copyInto(idb, to, data))) {
    console.warn(`velvet: ${to} already holds data, so the old ${from} database is kept`);
    return "kept";
  }
  if (!(await verify(idb, to, data))) {
    console.warn(`velvet: the copy of ${from} in ${to} doesn't match it, so ${from} is kept`);
    return "kept";
  }
  if (await heldElsewhere(idb, from, data.version)) {
    console.warn(`velvet: an old Prio tab still has ${from} open, so it is kept`);
    return "kept";
  }
  await deleteDb(idb, from);
  return "moved";
}

/** Whether Prio 0.7's sign-out wipe was pending (its backup database carries the flag). */
async function wipePending(idb: IDBFactory): Promise<boolean> {
  const bak = await openExisting(idb, PRIO_WIPE_BAK);
  if (bak === null) return false;
  try {
    if (![...bak.objectStoreNames].includes(PRIO_WIPE_FLAG)) return false;
    return (await done(bak.transaction(PRIO_WIPE_FLAG, "readonly").objectStore(PRIO_WIPE_FLAG).count())) > 0;
  } finally {
    bak.close();
  }
}

/** Moves Prio's databases to Velvet's names (see the top of this file). Resolves once there is nothing more to do now. */
export async function migrateLegacyDatabases(idb: IDBFactory | undefined = globalThis.indexedDB): Promise<void> {
  if (!idb) return;
  if (await wipePending(idb)) {
    for (const name of [PRIO, PRIO_SETTINGS, PRIO_WIPE_BAK]) await deleteDb(idb, name);
    return;
  }
  const replica = await moveDatabase(idb, PRIO, "velvet");
  // The settings belong to the replica: when the old replica is kept, the old settings stay with it.
  if (replica !== "kept") await moveDatabase(idb, PRIO_SETTINGS, "velvet-settings");
  // Without the flag, the backup is a settled wipe's leftover (0.7 deleted those at its next open).
  if (replica !== "kept") await deleteDb(idb, PRIO_WIPE_BAK);
}
