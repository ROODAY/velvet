import { describe, expect, it } from "vitest";
import { syncNeedsAction, syncText } from "./SyncStatus";

describe("syncText", () => {
  it("names the server of an unfinished upload, and asks for action", () => {
    const s = { status: "upload_pending", lastSyncedMs: null, pendingUpload: "https://new.example.com/sync" } as const;
    expect(syncText(s, 0)).toBe("This device's upload to new.example.com hasn't finished. Retry it, or use the server's tasks.");
    expect(syncNeedsAction(s)).toBe(true);
  });
});
