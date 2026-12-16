import { describe, expect, it } from "vitest";
import { findLinks } from "./links";

describe("findLinks", () => {
  // The same cases as the Android app's test/util/links_test.dart.
  it.each([
    ["no link here", []],
    ["https://a.example", ["https://a.example"]],
    ["see http://a.example/x?y=1#z and HTTPS://B.example now", ["http://a.example/x?y=1#z", "HTTPS://B.example"]],
    // Punctuation after a link isn't part of it.
    ["(https://a.example/x), then.", ["https://a.example/x"]],
    ["Read https://a.example/x.", ["https://a.example/x"]],
    ['"https://a.example/x"!', ["https://a.example/x"]],
    ["https://en.example/wiki/Velvet_(fabric)", ["https://en.example/wiki/Velvet_(fabric)"]],
    ["<https://a.example/x>", ["https://a.example/x"]],
    ["line\nhttps://a.example\nline", ["https://a.example"]],
    // Only http and https, and only with a host.
    ["javascript:alert(1) file:///c:/x ftp://a.example", []],
    ["https:// http://. mailto:a@b.example", []],
    ["xhttps://a.example", []],
  ])("in %j", (text, links) => {
    expect(findLinks(text).map((l) => text.slice(l.start, l.end))).toEqual(links);
    for (const l of findLinks(text)) expect(l.href).toMatch(/^https?:\/\/[^/]/);
  });
});
