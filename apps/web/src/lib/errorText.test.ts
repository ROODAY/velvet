import { describe, expect, it } from "vitest";
import { EngineError } from "../engine/rpc";
import { errorText } from "./errorText";

describe("errorText", () => {
  it("capitalises invalid input and adds a full stop", () => {
    expect(errorText(new EngineError({ kind: "invalid_input", message: "a repeating task needs a date" }))).toBe("A repeating task needs a date.");
  });
  it("leaves text already ending in . or ? alone", () => {
    expect(errorText(new EngineError({ kind: "invalid_input", message: "Why not?" }))).toBe("Why not?");
    expect(errorText(new EngineError({ kind: "invalid_input", message: "done." }))).toBe("Done.");
  });
  it("keeps other errors as they are", () => {
    expect(errorText(new EngineError({ kind: "storage", message: "disk full" }))).toBe("disk full");
    expect(errorText(new Error("plain"))).toBe("plain");
    expect(errorText("odd")).toBe("odd");
  });
});
