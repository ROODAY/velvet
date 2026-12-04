import { describe, expect, it } from "vitest";
import { foreignKeyWarning, keyServerUrl } from "./keyUrl";

const keyFor = (u: string) => "prio1:" + btoa(JSON.stringify({ u, c: "x", s: "y" })).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

describe("keyServerUrl", () => {
  it("reads the url, trimming whitespace", () => {
    expect(keyServerUrl(`  ${keyFor("https://a.example/sync")}\n`)).toBe("https://a.example/sync");
  });
  it("is null for anything unreadable", () => {
    for (const k of ["", "prio1:", "prio1:@@@", "prio1:" + btoa("not json"), "prio1:" + btoa("{}")]) expect(keyServerUrl(k)).toBeNull();
  });
});

describe("foreignKeyWarning", () => {
  const origin = "https://prio.example";
  it("is silent for this site's endpoint, a trailing slash, or an unknown url", () => {
    expect(foreignKeyWarning("https://prio.example/sync", origin)).toBeNull();
    expect(foreignKeyWarning("https://prio.example/sync/", origin)).toBeNull();
    expect(foreignKeyWarning(null, origin)).toBeNull();
  });
  it("warns for another server", () => {
    expect(foreignKeyWarning("http://127.0.0.1:9/sync", origin)).toBe("This key syncs with http://127.0.0.1:9/sync, which this site can't reach.");
  });
});
