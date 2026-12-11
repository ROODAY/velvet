/// <reference types="node" />
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import icons from "./icons.json";

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) return sources(p);
    return /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f) ? [p] : [];
  });
}

/** Every icon name the code can render: `<Icon name="x">`, `<Icon name={a ? "x" : "y"}>` and `icon="x"` props. */
function usedIcons(): Set<string> {
  const used = new Set<string>();
  for (const file of sources(join(import.meta.dirname, ".."))) {
    const text = readFileSync(file, "utf8");
    for (const m of text.matchAll(/(?:<Icon\b[^>]*?\bname=|\bicon=)(?:\{([^}]*)\}|"([a-z0-9_]+)")/g)) {
      if (m[2]) used.add(m[2]);
      else for (const s of (m[1] ?? "").matchAll(/"([a-z0-9_]+)"/g)) used.add(s[1]);
    }
  }
  return used;
}

describe("icon font subset", () => {
  it("icons subset covers used icons", () => {
    const listed = new Set<string>(icons);
    const used = usedIcons();
    expect(used.size).toBeGreaterThan(20); // the scan itself works
    const missing = [...used].filter((n) => !listed.has(n));
    expect(missing, "add these to src/assets/icons.json and run `python -I scripts/subset-icons.py`").toEqual([]);
  });
});
