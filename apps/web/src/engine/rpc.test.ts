import { describe, expect, it } from "vitest";
import { toErrorBody } from "./rpc";

describe("toErrorBody", () => {
  it("passes a known kind through", () => {
    expect(toErrorBody(new Error(JSON.stringify({ kind: "sync_rejected", message: "no" })))).toEqual({ kind: "sync_rejected", message: "no" });
  });
  it("passes the server-setting kinds through", () => {
    for (const kind of ["unknown_account", "history_mismatch"] as const) {
      expect(toErrorBody(new Error(JSON.stringify({ kind, message: "m" })))).toEqual({ kind, message: "m" });
    }
  });
  it("rejects unknown kind", () => {
    const body = toErrorBody(new Error(JSON.stringify({ kind: "made_up", message: "boom" })));
    expect(body.kind).toBe("storage");
    expect(body.message).toContain("boom");
  });
  it("turns non-JSON into a storage error", () => {
    expect(toErrorBody("plain")).toEqual({ kind: "storage", message: "plain" });
  });
});
