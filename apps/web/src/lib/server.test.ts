import { describe, expect, it } from "vitest";
import { foreignKeyWarning, ownSyncUrl } from "./server";

describe("ownSyncUrl", () => {
  it("is the origin's /sync", () => {
    expect(ownSyncUrl("https://velvet.example")).toBe("https://velvet.example/sync");
  });
});

describe("foreignKeyWarning", () => {
  const origin = "https://velvet.example";
  it("is silent for this site's servers, surrounding whitespace, a trailing slash, or nothing", () => {
    expect(foreignKeyWarning("https://velvet.example/sync", origin)).toBeNull();
    expect(foreignKeyWarning("  https://velvet.example/sync/ ", origin)).toBeNull();
    expect(foreignKeyWarning("https://velvet.example/other", origin)).toBeNull();
    expect(foreignKeyWarning("", origin)).toBeNull();
    expect(foreignKeyWarning(null, origin)).toBeNull();
  });
  it("warns for another site's server", () => {
    expect(foreignKeyWarning("http://127.0.0.1:9/sync", origin)).toBe("This site can't reach http://127.0.0.1:9/sync. It can only sync with a server at its own address.");
    expect(foreignKeyWarning("https://velvet.example.evil/sync", origin)).not.toBeNull();
  });
});
