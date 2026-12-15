import type { Page } from "@playwright/test";
import { expect, openApp, test } from "./fixtures";

// A browser that ran Prio 0.7 holds its replica in IndexedDB `prio` (schema 2 keys), its settings in `prio-settings`,
// and, while a sign-out wipe is pending, a flagged backup in `prio-wipe-bak`. Velvet copies the first two to its own
// names before the engine opens, then deletes them; a pending wipe still completes.

const META = "541ba0fa-68a3-541e-8651-0ff9a98bcca1";
const FROM_PRIO = "00000000-0000-4000-8000-000000000001";
const ALREADY = "00000000-0000-4000-8000-000000000002";

type Seed = { prio?: boolean; settings?: boolean; wipePending?: boolean; velvet?: boolean; velvetReplicaOnly?: boolean };

/** Writes 0.7-era databases (and optionally a Velvet one) from a same-origin page the app doesn't run on. */
async function seed(page: Page, what: Seed) {
  await page.goto("/icon.svg");
  await page.evaluate(
    async ({ what, META, FROM_PRIO, ALREADY }) => {
      const open = (name: string, upgrade: (db: IDBDatabase) => void) =>
        new Promise<IDBDatabase>((resolve, reject) => {
          const r = indexedDB.open(name, 1);
          r.onupgradeneeded = () => upgrade(r.result);
          r.onsuccess = () => resolve(r.result);
          r.onerror = () => reject(r.error);
        });
      const write = (db: IDBDatabase, stores: string[], f: (tx: IDBTransaction) => void) =>
        new Promise<void>((resolve, reject) => {
          const tx = db.transaction(stores, "readwrite");
          f(tx);
          tx.oncomplete = () => {
            db.close();
            resolve();
          };
          tx.onerror = () => reject(tx.error);
        });
      // TaskChampion 3.2's IndexedDB layout (taskchampion/src/storage/indexeddb/schema.rs).
      const replica = (db: IDBDatabase) => {
        db.createObjectStore("tasks");
        const ops = db.createObjectStore("operations", { autoIncrement: true });
        ops.createIndex("operations_by_uuid", "uuid");
        ops.createIndex("operations_by_unsynced", "unsynced");
        db.createObjectStore("sync_meta");
        db.createObjectStore("working_set");
      };
      if (what.prio) {
        const db = await open("prio", replica);
        await write(db, ["tasks", "operations"], (tx) => {
          const tasks = tx.objectStore("tasks");
          tasks.put(
            new Map([
              ["status", "prio-meta"],
              ["prio.kind", "meta"],
              ["prio.schema", "2"],
            ]),
            META,
          );
          tasks.put(
            new Map([
              ["description", "from Prio"],
              ["status", "pending"],
              ["entry", "1700000000"],
              ["prio.details", "notes from Prio"],
            ]),
            FROM_PRIO,
          );
          // The edit, not synced yet, as TaskChampion stores it.
          const ops = tx.objectStore("operations");
          ops.put({ uuid: FROM_PRIO, operation: { Create: { uuid: FROM_PRIO } }, unsynced: 1 });
          for (const [property, value] of [
            ["description", "from Prio"],
            ["status", "pending"],
            ["entry", "1700000000"],
            ["prio.details", "notes from Prio"],
          ])
            ops.put({
              uuid: FROM_PRIO,
              operation: { Update: { uuid: FROM_PRIO, property, old_value: null, value, timestamp: "2026-12-01T10:00:00Z" } },
              unsynced: 1,
            });
        });
      }
      if (what.settings) {
        const db = await open("prio-settings", (db) => db.createObjectStore("kv"));
        await write(db, ["kv"], (tx) => tx.objectStore("kv").put("local", "mode"));
      }
      if (what.wipePending) {
        const db = await open("prio-wipe-bak", (db) => {
          db.createObjectStore("tasks");
          db.createObjectStore("prio_wipe_flag");
        });
        await write(db, ["prio_wipe_flag"], (tx) => tx.objectStore("prio_wipe_flag").put(true, "pending"));
      }
      if (what.velvet) {
        const db = await open("velvet", replica);
        await write(db, ["tasks"], (tx) =>
          tx.objectStore("tasks").put(
            new Map([
              ["description", "already in Velvet"],
              ["status", "pending"],
              ["entry", "1700000000"],
            ]),
            ALREADY,
          ),
        );
        if (!what.velvetReplicaOnly) {
          const s = await open("velvet-settings", (db) => db.createObjectStore("kv"));
          await write(s, ["kv"], (tx) => tx.objectStore("kv").put("local", "mode"));
        }
      }
    },
    { what, META, FROM_PRIO, ALREADY },
  );
}

const databases = (page: Page) => page.evaluate(async () => (await indexedDB.databases()).map((d) => d.name).sort());

const openTasks = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { title: string; details: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => [n.task.title, n.task.details]);
  });

/** The stored map of `uuid` in `db`'s tasks store, and how many operations are unsynced. */
const stored = (page: Page, db: string, uuid: string) =>
  page.evaluate(
    ({ db, uuid }) =>
      new Promise<{ keys: string[]; unsynced: number }>((resolve, reject) => {
        const r = indexedDB.open(db);
        r.onerror = () => reject(r.error);
        r.onsuccess = () => {
          const tx = r.result.transaction(["tasks", "operations"]);
          const t = tx.objectStore("tasks").get(uuid);
          const n = tx.objectStore("operations").index("operations_by_unsynced").count();
          tx.oncomplete = () => {
            r.result.close();
            resolve({ keys: [...(t.result as Map<string, string>).keys()].sort(), unsynced: n.result });
          };
        };
      }),
    { db, uuid },
  );

test("a Prio 0.7 browser database moves to Velvet with its unsynced changes", async ({ freshPage: page }) => {
  await seed(page, { prio: true, settings: true });
  expect(await databases(page)).toEqual(["prio", "prio-settings"]);
  await openApp(page, { paired: false });
  // The settings came along: still "on this device only", no welcome screen.
  expect(await page.evaluate(() => window.__velvet!.call<string>({ op: "deviceMode" }))).toBe("local");
  await expect.poll(() => openTasks(page), { timeout: 15_000 }).toEqual([["from Prio", "notes from Prio"]]);
  expect(await databases(page)).toEqual(["velvet", "velvet-settings"]);
  // Migrated to schema 3 at open; the 0.7 edits are still waiting to sync, with the migration's after them.
  const t = await stored(page, "velvet", FROM_PRIO);
  expect(t.keys).toContain("velvet_details");
  expect(t.keys).not.toContain("prio.details");
  expect(t.unsynced).toBeGreaterThan(5);
});

test("a pending Prio sign-out wipe still completes", async ({ freshPage: page }) => {
  await seed(page, { prio: true, settings: true, wipePending: true });
  await openApp(page, { paired: false });
  expect(await page.evaluate(() => window.__velvet!.call<string>({ op: "deviceMode" }))).toBe("welcome");
  const names = await databases(page);
  for (const old of ["prio", "prio-settings", "prio-wipe-bak"]) expect(names).not.toContain(old);
});

test("an old database is kept when Velvet already holds data", async ({ freshPage: page }) => {
  await seed(page, { prio: true, settings: true, velvet: true });
  await openApp(page, { paired: false });
  await expect.poll(() => openTasks(page), { timeout: 15_000 }).toEqual([["already in Velvet", ""]]);
  const names = await databases(page);
  expect(names).toContain("prio");
  expect(names).toContain("prio-settings");
});

test("the old settings stay with an old replica that is kept", async ({ freshPage: page }) => {
  await seed(page, { prio: true, settings: true, velvet: true, velvetReplicaOnly: true });
  await openApp(page, { paired: false });
  await expect.poll(() => openTasks(page), { timeout: 15_000 }).toEqual([["already in Velvet", ""]]);
  const names = await databases(page);
  expect(names).toContain("prio");
  expect(names).toContain("prio-settings");
  // Not copied: the new settings database is the one the engine created, not the old settings.
  const old = await page.evaluate(
    () =>
      new Promise<unknown>((resolve, reject) => {
        const r = indexedDB.open("prio-settings");
        r.onerror = () => reject(r.error);
        r.onsuccess = () => {
          const g = r.result.transaction("kv").objectStore("kv").get("mode");
          g.onsuccess = () => {
            r.result.close();
            resolve(g.result);
          };
        };
      }),
  );
  expect(old).toBe("local");
});
