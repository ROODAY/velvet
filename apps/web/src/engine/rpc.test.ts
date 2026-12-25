import { describe, expect, it } from "vitest";
import { type SyncState, foldSyncState, syncStatusFor, toErrorBody } from "./rpc";

describe("toErrorBody", () => {
  it("passes a known kind through", () => {
    expect(toErrorBody(new Error(JSON.stringify({ kind: "sync_rejected", message: "no" })))).toEqual({ kind: "sync_rejected", message: "no" });
  });
  it("passes the server-setting kinds through", () => {
    for (const kind of ["unknown_account", "history_mismatch", "upload_pending"] as const) {
      expect(toErrorBody(new Error(JSON.stringify({ kind, message: "m" })))).toEqual({ kind, message: "m" });
    }
  });
  it("keeps an account error's code", () => {
    const e = new Error(JSON.stringify({ kind: "account", message: "disabled", code: "account_disabled" }));
    expect(toErrorBody(e)).toEqual({ kind: "account", message: "disabled", code: "account_disabled" });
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

describe("syncStatusFor", () => {
  it("gives each sync error kind its status", () => {
    expect(syncStatusFor("sync_rejected")).toBe("rejected");
    expect(syncStatusFor("unknown_account")).toBe("unknown_account");
    expect(syncStatusFor("history_mismatch")).toBe("history_mismatch");
    expect(syncStatusFor("sync_unreachable")).toBe("offline");
    expect(syncStatusFor("upload_pending")).toBe("upload_pending");
    expect(syncStatusFor("signed_out")).toBe("signed_out");
    expect(syncStatusFor("rotation_in_progress")).toBe("rotation_in_progress");
    expect(syncStatusFor("email_unconfirmed")).toBe("email_unconfirmed");
    expect(syncStatusFor("update_required")).toBe("update_required");
  });
  it("shows any other failure as one, not as idle", () => {
    for (const kind of ["invalid_input", "storage", "corrupt"] as const) expect(syncStatusFor(kind)).toBe("error");
  });
});

describe("foldSyncState", () => {
  const settled: SyncState = { status: "idle", lastSyncedMs: 1, keySettled: "adopted", applied: 2, leftOut: 1, putBack: 3 };
  const syncing: SyncState = { status: "syncing", lastSyncedMs: 1 };

  it("keeps an unrendered state's one-shot fields", () => {
    expect(foldSyncState(settled, syncing, false)).toEqual({ status: "syncing", lastSyncedMs: 1, keySettled: "adopted", applied: 2, leftOut: 1, putBack: 3 });
  });

  it("drops them once that state was rendered", () => {
    expect(foldSyncState(settled, syncing, true)).toBe(syncing);
  });

  it("the next state's own values win, and a local state takes none", () => {
    expect(foldSyncState(settled, { ...syncing, keySettled: "dropped" }, false)).toEqual({ ...syncing, keySettled: "dropped", applied: 2, leftOut: 1, putBack: 3 });
    const local: SyncState = { status: "local", lastSyncedMs: null };
    expect(foldSyncState(settled, local, false)).toBe(local);
  });
});
