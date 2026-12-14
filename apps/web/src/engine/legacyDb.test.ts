import { describe, expect, it, vi } from "vitest";
import { deleteLegacyDatabases } from "./legacyDb";

describe("deleteLegacyDatabases", () => {
  it("deletes the old Prio databases and nothing else", () => {
    const deleteDatabase = vi.fn();
    deleteLegacyDatabases({ deleteDatabase } as unknown as IDBFactory);
    expect(deleteDatabase.mock.calls.map((c) => c[0]).sort()).toEqual(["prio", "prio-settings", "prio-wipe-bak"]);
  });

  it("ignores errors, thrown or reported", () => {
    const throwing = { deleteDatabase: () => { throw new Error("blocked"); } } as unknown as IDBFactory;
    expect(() => deleteLegacyDatabases(throwing)).not.toThrow();
    const req: { onerror?: () => void } = {};
    const failing = { deleteDatabase: () => req } as unknown as IDBFactory;
    expect(() => deleteLegacyDatabases(failing)).not.toThrow();
    expect(req.onerror).toBeTypeOf("function");
    expect(() => req.onerror!()).not.toThrow();
  });

  it("does nothing without IndexedDB", () => {
    expect(() => deleteLegacyDatabases(undefined)).not.toThrow();
  });
});
