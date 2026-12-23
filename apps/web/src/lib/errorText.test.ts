import { describe, expect, it } from "vitest";
import { EngineError } from "../engine/rpc";
import { LIST_GONE, TAG_GONE, TASK_GONE, errorText, isTaskGone } from "./errorText";

describe("errorText", () => {
  it("capitalises invalid input and adds a full stop", () => {
    expect(errorText(new EngineError({ kind: "invalid_input", message: "a repeating task needs a date" }))).toBe("A repeating task needs a date.");
  });
  it("leaves text already ending in . or ? alone", () => {
    expect(errorText(new EngineError({ kind: "invalid_input", message: "Why not?" }))).toBe("Why not?");
    expect(errorText(new EngineError({ kind: "invalid_input", message: "done." }))).toBe("Done.");
  });
  it("says a task or list that isn't there any more was deleted", () => {
    const id = "0b9f2c4e-6a1d-4f3e-9c2b-7d8e5f6a1b2c";
    expect(errorText(new EngineError({ kind: "not_found", message: `not found: task ${id}` }))).toBe(TASK_GONE);
    expect(errorText(new EngineError({ kind: "not_found", message: 'not found: list Named("Errands")' }))).toBe(LIST_GONE);
    expect(errorText(new EngineError({ kind: "not_found", message: "not found: Errands" }))).toBe(LIST_GONE);
    expect(errorText(new EngineError({ kind: "not_found", message: 'not found: tag "errand"' }))).toBe(TAG_GONE);
  });
  it("knows the task itself is gone from any other failure", () => {
    expect(isTaskGone(new EngineError({ kind: "not_found", message: "not found: task a" }), "a")).toBe(true);
    expect(isTaskGone(new EngineError({ kind: "not_found", message: "not found: task b" }), "a")).toBe(false);
    expect(isTaskGone(new EngineError({ kind: "not_found", message: "not found: list a" }), "a")).toBe(false);
    expect(isTaskGone(new EngineError({ kind: "storage", message: "not found: task a" }), "a")).toBe(false);
    expect(isTaskGone(new Error("not found: task a"), "a")).toBe(false);
  });
  it("keeps other errors as they are", () => {
    expect(errorText(new EngineError({ kind: "storage", message: "disk full" }))).toBe("disk full");
    expect(errorText(new Error("plain"))).toBe("plain");
    expect(errorText("odd")).toBe("odd");
  });
});
