import { describe, expect, it } from "vitest";
import { buildJoinLink, foreignKeyWarning, ownSyncUrl, parseJoinInput } from "./joinLink";

const keyFor = (u: string) => "prio1:" + btoa(JSON.stringify({ u, c: "x", s: "y" })).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");

describe("buildJoinLink / parseJoinInput", () => {
  it("round-trips a server URL holding ? and &", () => {
    const server = "https://tasks.example.com/sync?a=1&b=2";
    const key = keyFor("https://new.example.com/sync");
    const link = buildJoinLink(server, key);
    expect(link).toBe(`prio://join?server=${encodeURIComponent(server)}&key=${key}`);
    expect(parseJoinInput(link)).toEqual({ server, key });
  });

  it("reads a bare key's URL for the fill-in", () => {
    const key = keyFor("https://tasks.example.com/sync");
    expect(parseJoinInput(key)).toEqual({ server: "https://tasks.example.com/sync", key });
  });

  it("drops whitespace inside a pasted key or link", () => {
    const key = keyFor("https://tasks.example.com/sync");
    const broken = `  ${key.slice(0, 10)}\n ${key.slice(10, 30)}\t${key.slice(30)}\n`;
    expect(parseJoinInput(broken)).toEqual({ server: "https://tasks.example.com/sync", key });
    const link = buildJoinLink("https://tasks.example.com/sync", key);
    expect(parseJoinInput(`${link.slice(0, 20)}\n${link.slice(20)} `)).toEqual({ server: "https://tasks.example.com/sync", key });
  });

  it("gives null for garbage", () => {
    for (const t of ["", "   ", "hello", "https://tasks.example.com/sync", "prio://join?server=x", "prio://other?key=prio1:abc", "prio2:abc"]) {
      expect(parseJoinInput(t)).toBeNull();
    }
  });

  it("keeps a key whose URL can't be read, with no server", () => {
    expect(parseJoinInput("prio1:@@@")).toEqual({ server: null, key: "prio1:@@@" });
    expect(parseJoinInput("prio://join?key=prio1:abc")).toEqual({ server: null, key: "prio1:abc" });
  });
});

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
