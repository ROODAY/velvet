import { describe, expect, it } from "vitest";
import type { Me } from "../core/generated/Me";
import { type SessionDeps, chooseLocalOnly, deviceModeOf, forgetAccount, pendingOutcome, settleAborted, signedSession, syncAttempt } from "./session";
import { type SettingsMap, createSettings, memoryKv } from "./settings";

const SERVER = "https://tasks.example.com/sync";
const ID = "11111111-1111-4111-8111-111111111111";
const NEW_ID = "22222222-2222-4222-8222-222222222222";
const OTHER = "33333333-3333-4333-8333-333333333333";
const KEY = "k".repeat(43);
const NEW_KEY = "n".repeat(43);

const err = (kind: string, message = kind, code?: string) => new Error(JSON.stringify({ kind, message, ...(code && { code }) }));

const me = (client_id: string): Me => ({ email: "a@example.test", email_verified: true, client_id, key_format: 2 });

const signedIn: Partial<SettingsMap> = {
  server: SERVER,
  session: "t".repeat(43),
  account: { email: "a@example.test", clientId: ID, keyFormat: 2 },
  encryptionKey: KEY,
  lastClientId: ID,
};

/** Fake settings and core that log every request, in order. */
function fakes(initial: Partial<SettingsMap>, over: Partial<SessionDeps> = {}) {
  const kv = memoryKv(initial);
  const log: string[] = [];
  const deps: SessionDeps = {
    settings: createSettings(kv),
    syncSession: (cfg) => {
      log.push(`sync ${cfg.client_id}`);
      return Promise.resolve({ putBack: 0, leftOut: 0 });
    },
    joinSession: (cfg, last, mode) => {
      log.push(`join ${cfg.client_id} last=${last} mode=${mode}`);
      return Promise.resolve({ putBack: 0, leftOut: 0 });
    },
    rejoin: (cfg) => {
      log.push(`rejoin ${cfg.client_id} key=${cfg.key === NEW_KEY ? "new" : "old"}`);
      return Promise.resolve({ applied: 2, leftOut: 1 });
    },
    me: () => {
      log.push("me");
      return Promise.resolve(me(ID));
    },
    pendingUpload: () => Promise.resolve(null),
    knowsAccount: () => Promise.resolve(false),
    isMoved: () => {
      log.push("isMoved");
      return Promise.resolve(false);
    },
    started: () => log.push("started"),
    ...over,
  };
  return { kv: kv.data, log, deps };
}

describe("syncAttempt", () => {
  it("no session is signed out without a request", async () => {
    const f = fakes({ ...signedIn, session: undefined });
    f.kv.delete("session");
    expect(await syncAttempt(f.deps)).toEqual({ status: "signed_out" });
    expect(f.log).toEqual([]);
  });

  it("a failure with no status of its own is an error, not idle", async () => {
    const f = fakes(signedIn, { syncSession: () => Promise.reject(new Error(JSON.stringify({ kind: "storage", message: "no" }))) });
    expect(await syncAttempt(f.deps)).toEqual({ status: "error", error: { kind: "storage", message: "no" } });
  });

  it("no account is local", async () => {
    const f = fakes({});
    expect(await syncAttempt(f.deps)).toEqual({ status: "local" });
    expect(f.log).toEqual([]);
  });

  it("a plain sync goes through the session", async () => {
    const f = fakes(signedIn);
    expect(await syncAttempt(f.deps)).toEqual({ status: "idle", synced: true });
    expect(f.log).toEqual(["started", `sync ${ID}`]);
  });

  it("signed_out deletes the session and keeps the key", async () => {
    const f = fakes(signedIn, { syncSession: () => Promise.reject(err("signed_out")) });
    expect((await syncAttempt(f.deps)).status).toBe("signed_out");
    expect(f.kv.has("session")).toBe(false);
    expect(f.kv.get("encryptionKey")).toBe(KEY);
    expect(f.kv.get("account")).toEqual(signedIn.account);
  });

  it("rotation in progress is its own status", async () => {
    const f = fakes(signedIn, { syncSession: () => Promise.reject(err("rotation_in_progress")) });
    expect((await syncAttempt(f.deps)).status).toBe("rotation_in_progress");
  });

  it("rejected asks me: unconfirmed", async () => {
    const f = fakes(signedIn, {
      syncSession: () => Promise.reject(err("sync_rejected")),
      me: () => Promise.reject(err("email_unconfirmed")),
    });
    expect((await syncAttempt(f.deps)).status).toBe("email_unconfirmed");
    expect(f.kv.has("session")).toBe(true);
  });

  it("rejected asks me: disabled", async () => {
    const f = fakes(signedIn, {
      syncSession: () => Promise.reject(err("sync_rejected")),
      me: () => Promise.reject(err("account", "This account is disabled.", "account_disabled")),
    });
    expect((await syncAttempt(f.deps)).status).toBe("disabled");
  });

  it("rejected asks me: another client id signs out", async () => {
    const f = fakes(signedIn, {
      syncSession: () => Promise.reject(err("sync_rejected")),
      me: () => Promise.resolve(me(OTHER)),
    });
    expect((await syncAttempt(f.deps)).status).toBe("signed_out");
    expect(f.kv.has("session")).toBe(false);
    expect(f.kv.get("encryptionKey")).toBe(KEY);
  });

  it("rejected asks me: a client id from before says the server was restored, until the next sign-in", async () => {
    const f = fakes(signedIn, {
      syncSession: () => Promise.reject(err("sync_rejected")),
      me: () => Promise.resolve(me(OTHER)),
      knowsAccount: (id) => Promise.resolve(id === OTHER),
    });
    expect(await syncAttempt(f.deps)).toEqual({ status: "signed_out", restored: true });
    expect(await syncAttempt(f.deps)).toEqual({ status: "signed_out", restored: true });
  });

  it("rejected asks me: the same account stays rejected", async () => {
    const f = fakes(signedIn, { syncSession: () => Promise.reject(err("sync_rejected")) });
    expect((await syncAttempt(f.deps)).status).toBe("rejected");
    expect(f.kv.has("session")).toBe(true);
  });

  it("unreachable and an opaque redirect is moved", async () => {
    const f = fakes(signedIn, {
      syncSession: () => Promise.reject(err("sync_unreachable")),
      isMoved: (server) => Promise.resolve(server === SERVER),
    });
    expect((await syncAttempt(f.deps)).status).toBe("moved");
  });

  it("unreachable otherwise is offline", async () => {
    const f = fakes(signedIn, { syncSession: () => Promise.reject(err("sync_unreachable")) });
    expect((await syncAttempt(f.deps)).status).toBe("offline");
    expect(f.log).toContain("isMoved");
  });

  it("a pending key is adopted and rejoined", async () => {
    const f = fakes(
      { ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: ID, key: NEW_KEY } },
      { me: () => Promise.resolve({ ...me(NEW_ID), key_format: 2 }) },
    );
    expect(await syncAttempt(f.deps)).toEqual({ status: "idle", synced: true, keySettled: "adopted", applied: 2, leftOut: 1 });
    expect(f.log).toEqual(["started", `rejoin ${NEW_ID} key=new`]);
    expect(f.kv.get("encryptionKey")).toBe(NEW_KEY);
    expect(f.kv.get("account")).toEqual({ email: "a@example.test", clientId: NEW_ID, keyFormat: 2 });
    expect(f.kv.get("lastClientId")).toBe(NEW_ID);
    expect(f.kv.has("pendingKey")).toBe(false);
  });

  it("a pending key whose rejoin failed is kept for the next try", async () => {
    const f = fakes(
      { ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: ID, key: NEW_KEY } },
      { me: () => Promise.resolve(me(NEW_ID)), rejoin: () => Promise.reject(err("sync_unreachable")) },
    );
    expect((await syncAttempt(f.deps)).status).toBe("offline");
    expect(f.kv.get("pendingKey")).toEqual({ client_id: NEW_ID, old_client_id: ID, key: NEW_KEY });
    expect(f.kv.get("encryptionKey")).toBe(NEW_KEY);
    expect(f.kv.get("lastClientId")).toBe(ID);
  });

  it("a pending key kept while the old id stands is rotation_unfinished", async () => {
    const f = fakes({ ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: ID, key: NEW_KEY } });
    expect((await syncAttempt(f.deps)).status).toBe("rotation_unfinished");
    expect(f.log).toEqual(["started", "me"]);
    expect(f.kv.has("pendingKey")).toBe(true);
    expect(f.kv.get("encryptionKey")).toBe(KEY);
  });

  it("a pending key whose history has no tasks offers the upload", async () => {
    const f = fakes(
      { ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: ID, key: NEW_KEY } },
      { me: () => Promise.resolve(me(NEW_ID)), rejoin: () => Promise.reject(err("invalid_input", "no tasks", "no_tasks")) },
    );
    expect((await syncAttempt(f.deps)).status).toBe("unknown_account");
  });

  it("a pending key of a rotation that didn't go through is dropped, then it syncs", async () => {
    const f = fakes({ ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: OTHER, key: NEW_KEY } });
    expect(await syncAttempt(f.deps)).toEqual({ status: "idle", synced: true, keySettled: "dropped" });
    expect(f.kv.has("pendingKey")).toBe(false);
    expect(f.log).toEqual(["started", "me", `sync ${ID}`]);
  });

  it("a dropped pending key is reported even when the sync after it fails", async () => {
    const f = fakes({ ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: OTHER, key: NEW_KEY } }, { syncSession: () => Promise.reject(err("sync_unreachable")) });
    expect(await syncAttempt(f.deps)).toMatchObject({ status: "offline", keySettled: "dropped" });
  });

  it("a pending key with the server unreachable is offline", async () => {
    const f = fakes(
      { ...signedIn, pendingKey: { client_id: NEW_ID, old_client_id: ID, key: NEW_KEY } },
      { me: () => Promise.reject(err("sync_unreachable")) },
    );
    expect((await syncAttempt(f.deps)).status).toBe("offline");
    expect(f.kv.has("pendingKey")).toBe(true);
  });

  it("says what this device put back on a server that had lost it", async () => {
    const f = fakes(signedIn, { syncSession: () => Promise.resolve({ putBack: 2, leftOut: 1 }) });
    expect(await syncAttempt(f.deps)).toEqual({ status: "idle", synced: true, putBack: 2, leftOut: 1 });
  });

  it("a first sync after signup joins", async () => {
    const f = fakes({ ...signedIn, lastClientId: undefined });
    f.kv.delete("lastClientId");
    expect((await syncAttempt(f.deps)).status).toBe("idle");
    expect(f.log).toEqual(["started", `join ${ID} last=null mode=null`]);
    expect(f.kv.get("lastClientId")).toBe(ID);
  });

  it("a join that needs a choice is history_mismatch", async () => {
    const f = fakes(
      { ...signedIn, lastClientId: OTHER },
      { joinSession: () => Promise.reject(err("invalid_input", "choose how to join", "choose_join")) },
    );
    expect((await syncAttempt(f.deps)).status).toBe("history_mismatch");
    expect(f.kv.get("lastClientId")).toBe(OTHER);
  });
});

describe("pendingOutcome", () => {
  it("follows the core", () => {
    expect(pendingOutcome(NEW_ID, ID, false, NEW_ID)).toBe("adopt");
    expect(pendingOutcome(NEW_ID, ID, false, ID)).toBe("keep");
    expect(pendingOutcome(NEW_ID, ID, true, ID)).toBe("drop");
    expect(pendingOutcome(NEW_ID, ID, false, OTHER)).toBe("drop");
    expect(pendingOutcome(NEW_ID, ID, true, null)).toBe("keep");
  });
});

describe("settleAborted", () => {
  const pendingKey = { client_id: NEW_ID, old_client_id: ID, key: NEW_KEY };
  async function run(initial: Partial<SettingsMap>, now: string) {
    const f = fakes(initial);
    const adopted: string[] = [];
    const x = (await signedSession(f.deps.settings))!;
    const out = await settleAborted(
      f.deps.settings,
      x,
      () => Promise.resolve(me(now)),
      (_x, p) => {
        adopted.push(p.client_id);
        return Promise.resolve({ applied: 3, leftOut: 1 });
      },
    );
    return { out, adopted, kv: f.kv };
  }

  it("adopts a pending key whose replacement had gone through", async () => {
    const r = await run({ ...signedIn, pendingKey }, NEW_ID);
    expect(r.out).toEqual({ outcome: "adopted", applied: 3, leftOut: 1 });
    expect(r.adopted).toEqual([NEW_ID]);
  });

  it("drops a pending key whose replacement never went through", async () => {
    const r = await run({ ...signedIn, pendingKey }, ID);
    expect(r.out).toEqual({ outcome: "cancelled", dropped: true });
    expect(r.adopted).toEqual([]);
    expect(r.kv.has("pendingKey")).toBe(false);
  });

  it("without a pending key is a plain cancel", async () => {
    const r = await run(signedIn, ID);
    expect(r.out).toEqual({ outcome: "cancelled", dropped: false });
  });
});

describe("local only", () => {
  it("choosing it, or forgetting a signed-out account, makes the device local", async () => {
    const kv = memoryKv({ lastClientId: ID });
    const s = createSettings(kv);
    expect(await deviceModeOf(s)).toBe("welcome");
    await chooseLocalOnly(s);
    expect(await deviceModeOf(s)).toBe("local");

    const signedOut = memoryKv(signedIn);
    signedOut.data.delete("session");
    await forgetAccount(createSettings(signedOut), true);
    expect(signedOut.data.has("account")).toBe(false);
    expect(await deviceModeOf(createSettings(signedOut))).toBe("local");
  });

  it("is refused while signed in", async () => {
    const s = createSettings(memoryKv(signedIn));
    await expect(chooseLocalOnly(s)).rejects.toThrow("sign out before choosing local only");
    expect(await deviceModeOf(s)).toBe("synced");
    expect(await s.get("session")).not.toBeNull();
  });

  it("a signed-out device forgets its account and keeps its tasks and its pending key, local", async () => {
    // A rotation's commit came back unknown, then a sign-out: the pending key may be the only copy of the new key.
    const pendingKey = { key: NEW_KEY, client_id: NEW_ID, old_client_id: ID };
    const kv = memoryKv({ ...signedIn, pendingKey });
    kv.delete("session");
    const s = createSettings(kv);
    await chooseLocalOnly(s);
    expect(await deviceModeOf(s)).toBe("local");
    for (const name of ["session", "account", "server", "encryptionKey", "lastClientId"] as const) expect(await s.get(name)).toBeNull();
    expect(await s.get("pendingKey")).toEqual(pendingKey);
  });

  it("a deleted account's pending key goes with it", async () => {
    const pendingKey = { key: NEW_KEY, client_id: NEW_ID, old_client_id: ID };
    const s = createSettings(memoryKv({ ...signedIn, pendingKey }));
    await forgetAccount(s, true);
    expect(await deviceModeOf(s)).toBe("local");
    for (const name of ["session", "account", "server", "encryptionKey", "lastClientId", "pendingKey"] as const) expect(await s.get(name)).toBeNull();
  });

  it("forgetting an account keeps another account's pending key", async () => {
    const pendingKey = { key: NEW_KEY, client_id: NEW_ID, old_client_id: OTHER };
    const kv = memoryKv({ ...signedIn, pendingKey });
    kv.delete("session");
    const s = createSettings(kv);
    await forgetAccount(s, true);
    expect(await s.get("pendingKey")).toEqual(pendingKey);
    expect(await s.get("account")).toBeNull();
    expect(await s.get("lastClientId")).toBeNull();
  });
});
