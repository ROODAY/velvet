import { describe, expect, it } from "vitest";
import { migrateLegacyDatabases } from "./legacyDb";

// The copy itself needs a real IndexedDB: e2e/legacy-db.spec.ts covers it in the browsers.
describe("migrateLegacyDatabases", () => {
  it("does nothing without IndexedDB", async () => {
    await expect(migrateLegacyDatabases(undefined)).resolves.toBeUndefined();
  });
});
