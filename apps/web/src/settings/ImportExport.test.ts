import { describe, expect, it } from "vitest";
import type { ImportReport } from "../core/generated/ImportReport";
import { reportText, twAddedText, twPreviewText } from "./ImportExport";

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

describe("twPreviewText", () => {
  it("says how many are new, already here and unreadable", () => {
    expect(twPreviewText({ new_tasks: 2, already_present: 1, unreadable: ["entry 3: bad"] })).toBe("2 new, 1 already here, 1 unreadable");
  });

  it("counts zero unreadable when the list is empty", () => {
    expect(twPreviewText({ new_tasks: 0, already_present: 3, unreadable: [] })).toBe("0 new, 3 already here, 0 unreadable");
  });
});

describe("twAddedText", () => {
  it("says Added N tasks", () => {
    expect(twAddedText(2)).toBe("Added 2 tasks");
    expect(twAddedText(1)).toBe("Added 1 task");
  });
});
