import { describe, expect, it } from "vitest";
import { uploadToNewServer } from "./upload";

/** A fake settings store and core that log what happens, in order. */
function fakes(opts: { fails?: boolean; pendingAfter: string | null }) {
  const log: string[] = [];
  let stored: string | null = "https://tasks.example.com/sync";
  return {
    log,
    stored: () => stored,
    deps: {
      getServer: () => Promise.resolve(stored),
      setServer: (s: string | null) => {
        log.push(`setServer ${s}`);
        stored = s;
        return Promise.resolve();
      },
      upload: () => {
        log.push(`upload (server is ${stored})`);
        return opts.fails ? Promise.reject(new Error("boom")) : Promise.resolve();
      },
      pendingUpload: () => Promise.resolve(opts.pendingAfter),
    },
  };
}

const NEW = "https://new.example.com/sync";

describe("uploadToNewServer", () => {
  it("stores the new server before the upload starts", async () => {
    const f = fakes({ pendingAfter: null });
    await uploadToNewServer(f.deps, NEW);
    expect(f.log).toEqual([`setServer ${NEW}`, `upload (server is ${NEW})`]);
    expect(f.stored()).toBe(NEW);
  });

  it("keeps the new server when the upload failed after the core marked it pending", async () => {
    const f = fakes({ fails: true, pendingAfter: NEW });
    await expect(uploadToNewServer(f.deps, NEW)).rejects.toThrow("boom");
    // The next sync goes to the new server, where the core retries the upload.
    expect(f.stored()).toBe(NEW);
  });

  it("puts the old server back when the upload was refused before anything changed", async () => {
    const f = fakes({ fails: true, pendingAfter: null });
    await expect(uploadToNewServer(f.deps, NEW)).rejects.toThrow("boom");
    expect(f.stored()).toBe("https://tasks.example.com/sync");
  });
});
