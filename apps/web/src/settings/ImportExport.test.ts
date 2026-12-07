import { describe, expect, it } from "vitest";
import type { ImportReport } from "../core/generated/ImportReport";
import { reportText } from "./ImportExport";

const base: ImportReport = {
  lists_created: 1,
  tasks_created: 2,
  tasks_updated: 0,
  skipped: 3,
  repeats: [],
};

describe("reportText", () => {
  it("is just the summary when nothing repeats", () => {
    expect(reportText(base)).toBe("1 list created, 2 tasks created, 0 tasks updated, 3 skipped");
  });

  it("lists the repeats to re-create on its own line", () => {
    expect(reportText({ ...base, repeats: ["A", "B"] })).toBe(
      "1 list created, 2 tasks created, 0 tasks updated, 3 skipped\nRe-create these repeats by hand: A, B",
    );
  });
});
