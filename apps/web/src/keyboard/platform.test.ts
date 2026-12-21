import { describe, expect, it } from "vitest";
import { isMac, isSearchKey, searchKeys } from "./platform";

const key = (k: Partial<Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">>) => ({ key: "f", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...k });

describe("isMac", () => {
  it("reads userAgentData's platform first, else navigator.platform", () => {
    expect(isMac({ platform: "MacIntel" })).toBe(true);
    expect(isMac({ platform: "Win32", userAgentData: { platform: "macOS" } })).toBe(true);
    expect(isMac({ platform: "MacIntel", userAgentData: { platform: "Windows" } })).toBe(false);
    expect(isMac({ platform: "Linux x86_64" })).toBe(false);
    expect(isMac({})).toBe(false);
  });
});

describe("isSearchKey", () => {
  it("is Cmd+F on a Mac, where Ctrl+F is the text field's cursor forward", () => {
    expect(isSearchKey(key({ metaKey: true }), true)).toBe(true);
    expect(isSearchKey(key({ ctrlKey: true }), true)).toBe(false);
    expect(searchKeys(true)).toBe("Cmd+F");
  });
  it("is Ctrl+F elsewhere, not the Windows or Meta key", () => {
    expect(isSearchKey(key({ ctrlKey: true, key: "F" }), false)).toBe(true);
    expect(isSearchKey(key({ metaKey: true }), false)).toBe(false);
    expect(isSearchKey(key({ ctrlKey: true, shiftKey: true }), false)).toBe(false);
    expect(isSearchKey(key({ ctrlKey: true, altKey: true }), false)).toBe(false);
    expect(searchKeys(false)).toBe("Ctrl+F");
  });
});
