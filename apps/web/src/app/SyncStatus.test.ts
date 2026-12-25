import { describe, expect, it } from "vitest";
import type { SyncState } from "../engine/rpc";
import { syncNeedsAction, syncOpensSettings, syncText } from "./SyncStatus";

describe("syncText", () => {
  it("names the server of an unfinished upload, and asks for action", () => {
    const s = { status: "upload_pending", lastSyncedMs: null, pendingUpload: "https://new.example.com/sync" } as const;
    expect(syncText(s, 0)).toBe("This device's upload to new.example.com hasn't finished. Use the server's tasks to keep syncing.");
    expect(syncNeedsAction(s)).toBe(true);
  });
});

describe("a server restored to before this device's key", () => {
  it("asks for the password", () => {
    expect(syncText({ status: "signed_out", lastSyncedMs: 1, restored: true }, 2)).toBe(
      "Your server was restored to before you changed your key. Enter your password to put your tasks back.",
    );
  });
});

describe("a newer Velvet's data", () => {
  it("says to update, in red", () => {
    const s = { status: "update_required", lastSyncedMs: null } as const;
    expect(syncText(s, 0)).toBe("Update Velvet to keep syncing");
    expect(syncNeedsAction(s)).toBe(true);
  });
});

describe("a sync that failed for another reason", () => {
  it("says so, in red, instead of looking synced", () => {
    const s = { status: "error", lastSyncedMs: 1 } as const;
    expect(syncText(s, 2)).toBe("Couldn't sync. Velvet will try again.");
    expect(syncNeedsAction(s)).toBe(true);
  });
});

describe("the account statuses", () => {
  const at = (status: SyncState["status"]): SyncState => ({ status, lastSyncedMs: null });
  it("ask for action, except a key replacement in progress", () => {
    for (const s of ["signed_out", "email_unconfirmed", "rotation_unfinished", "disabled", "update_required", "moved"] as const) expect(syncNeedsAction(at(s))).toBe(true);
    expect(syncNeedsAction(at("rotation_in_progress"))).toBe(false);
  });
  it("open Settings from the indicator only when signed out", () => {
    expect(syncOpensSettings(at("signed_out"))).toBe(true);
    for (const s of ["idle", "offline", "email_unconfirmed", "disabled", "update_required", "moved"] as const) expect(syncOpensSettings(at(s))).toBe(false);
  });
});
