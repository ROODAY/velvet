import { describe, expect, it } from "vitest";
import { foreignKeyWarning, ownSyncUrl } from "./server";

describe("ownSyncUrl", () => {
  it("is the origin's /sync", () => {
    expect(ownSyncUrl("https://prio.example")).toBe("https://prio.example/sync");
  });
});

describe("foreignKeyWarning", () => {
  const origin = "https://prio.example";
  it("is silent for this site's servers, surrounding whitespace, a trailing slash, or nothing", () => {
    expect(foreignKeyWarning("https://prio.example/sync", origin)).toBeNull();
    expect(foreignKeyWarning("  https://prio.example/sync/ ", origin)).toBeNull();
    expect(foreignKeyWarning("https://prio.example/other", origin)).toBeNull();
    expect(foreignKeyWarning("", origin)).toBeNull();
    expect(foreignKeyWarning(null, origin)).toBeNull();
  });
  it("warns for another site's server", () => {
    expect(foreignKeyWarning("http://127.0.0.1:9/sync", origin)).toBe("This site can't reach http://127.0.0.1:9/sync. It can only sync with a server at its own address.");
    expect(foreignKeyWarning("https://prio.example.evil/sync", origin)).not.toBeNull();
  });
});
