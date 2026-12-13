import { describe, expect, it } from "vitest";
import { createSettings, memoryKv } from "./settings";

describe("settings", () => {
  it("a stored account with keyFormat 1 reads as none", async () => {
    const kv = memoryKv();
    kv.data.set("account", { email: "a@example.test", clientId: "c1", keyFormat: 1 });
    expect(await createSettings(kv).get("account")).toBeNull();
    kv.data.set("account", { email: "a@example.test", clientId: "c1", keyFormat: 2 });
    expect(await createSettings(kv).get("account")).toEqual({ email: "a@example.test", clientId: "c1", keyFormat: 2 });
  });
});
