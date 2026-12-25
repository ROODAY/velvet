import { describe, expect, it } from "vitest";
import type { ServerInfo } from "../core/generated/ServerInfo";
import { type SignInDeps, changesAdded, changesReport, createSignIn } from "./signin";
import { toErrorBody } from "./rpc";
import { type PutBack, chooseLocalOnly, deviceModeOf } from "./session";
import { type SettingsMap, createSettings, memoryKv } from "./settings";

const SERVER = "https://tasks.example.com/sync";
const ID = "11111111-1111-4111-8111-111111111111";
const NEW_ID = "44444444-4444-4444-8444-444444444444";
const OTHER = "33333333-3333-4333-8333-333333333333";
const EMAIL = "a@example.test";
const KEY = "k".repeat(43);
const NEW_KEY = "n".repeat(43);
const WRONG = "w".repeat(43);
const TOKEN = "t".repeat(43);

const err = (kind: string, message = kind, code?: string) => new Error(JSON.stringify({ kind, message, ...(code && { code }) }));

const OTHER_TASKS = err("history_mismatch", "this server's history doesn't match this device's: this account holds other tasks", "other_tasks");

type Opts = {
  info?: Partial<ServerInfo>;
  /** What the account holds for the right key: `unlocks` or `no_data`. */
  data?: "unlocks" | "no_data";
  /** The key that unlocks the account's data. */
  rightKey?: string;
  ask?: boolean;
  pendingUpload?: string | null;
  /** This device holds a task or list. */
  local?: boolean;
  /** The accounts this device had before. */
  known?: string[];
  /** The uid the server sends for the account. */
  uid?: string;
};

/** Fake settings and core: every request and every stored setting is logged, in order. */
function fakes(initial: Partial<SettingsMap>, opts: Opts = {}, over: Partial<SignInDeps> = {}) {
  const kv = memoryKv(initial);
  const log: string[] = [];
  const put = kv.put;
  kv.put = (name, value) => {
    log.push(`put ${name}`);
    return put(name, value);
  };
  const del = kv.delete;
  kv.delete = (name) => {
    log.push(`del ${name}`);
    return del(name);
  };
  const right = opts.rightKey ?? KEY;
  const signed = { token: TOKEN, client_id: ID, key_format: 2, ...(opts.uid !== undefined && { uid: opts.uid }) };
  const deps: SignInDeps = {
    settings: createSettings(kv),
    deviceName: "Velvet web on Chrome, Windows",
    normalizeServer: (s) => s.replace(/\/+$/, ""),
    info: () => Promise.resolve({ signup: "open", smtp: false, email_confirmation: false, version: "t", push: false, vapid_public_key: null, ...opts.info }),
    signup: () => {
      log.push("signup");
      return Promise.resolve(signed);
    },
    login: () => {
      log.push("login");
      return Promise.resolve(signed);
    },
    redeem: () => {
      log.push("redeem");
      return Promise.resolve(signed);
    },
    logout: () => {
      log.push("logout");
      return Promise.resolve();
    },
    me: () => Promise.resolve({ email: EMAIL, email_verified: true, client_id: ID, key_format: 2 }),
    parseKey: (text) => {
      const t = text.trim();
      if (t.startsWith("words ")) return { key: t.slice(6) };
      if (t.length !== 43) throw err("invalid_input", "not a key");
      return { key: t };
    },
    parsePairCode: () => ({ kind: "pair", server: SERVER, grant: "g", key: KEY }),
    newKey: () => NEW_KEY,
    keyWords: (raw) => `words of ${raw === NEW_KEY ? "the new key" : "a key"}`,
    probeSession: () => Promise.resolve(opts.data === "no_data" ? "no_data" : "has_data"),
    checkSessionKey: (cfg) => {
      log.push(`check ${cfg.key === NEW_KEY ? "new" : cfg.key === right ? "right" : "wrong"}`);
      if (opts.data === "no_data") return Promise.resolve("no_data");
      return cfg.key === right ? Promise.resolve("unlocks") : Promise.reject(err("wrong_key", "This key doesn't unlock this account's tasks."));
    },
    checkJoinSession: () => Promise.resolve({ ask: opts.ask ?? false, same_account: false, remote_tasks: 1, local_tasks: 1 }),
    knowsAccount: (id) => Promise.resolve(opts.known?.includes(id) ?? false),
    putBack: (cfg, password, current) => {
      log.push(`put back ${cfg.client_id === ID && cfg.key === right ? "right" : "wrong"} ${password} ${current}`);
      return Promise.resolve({ client_id: NEW_ID, key_format: 2 });
    },
    joinSession: (_cfg, last, mode) => {
      log.push(`join last=${last} mode=${mode}`);
      return Promise.resolve({ putBack: 0, leftOut: 0 });
    },
    rejoin: () => {
      log.push("rejoin");
      return Promise.resolve({ applied: 3, leftOut: 1 });
    },
    uploadSession: () => {
      log.push("upload");
      return Promise.resolve();
    },
    pendingUpload: () => Promise.resolve(opts.pendingUpload ?? null),
    hasLocalData: () => Promise.resolve(opts.local ?? false),
    clear: () => {
      log.push("clear");
      return Promise.resolve();
    },
    ...over,
  };
  return { kv: kv.data, log, settings: deps.settings, signIn: createSignIn(deps) };
}

const stored = (f: { kv: Map<string, unknown> }) => [...f.kv.keys()].sort();

describe("sign-in", () => {
  // Rule 1: the session.
  it("wrong credentials say to confirm the address when the server requires it", async () => {
    const wrong = () => Promise.reject(err("account", "The email address or password is wrong.", "wrong_credentials"));
    const f = fakes({}, { info: { email_confirmation: true } }, { login: wrong });
    await expect(f.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow("Couldn't sign in. Check your password, or confirm your email first.");
    const g = fakes({}, {}, { login: wrong });
    await expect(g.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow("The email address or password is wrong.");
  });

  it("an unreachable or foreign server says so", async () => {
    const f = fakes({}, {}, { login: () => Promise.reject(err("sync_unreachable", "sync server unreachable: x")) });
    await expect(f.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow("Couldn't reach that address.");
    const g = fakes({}, {}, { login: () => Promise.reject(err("account", "the server answered HTTP 404", "http_404")) });
    await expect(g.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow("That address isn't a Velvet server.");
  });

  it("a pairing code signs in with its key", async () => {
    const f = fakes({});
    expect(await f.signIn.redeemCode("velvettasks://pair?x")).toEqual({ step: "done", applied: 0, leftOut: 0 });
    expect(f.log.slice(0, 2)).toEqual(["redeem", "check right"]);
  });

  // Rule 2: the key.
  it("invalid_input from parseKey stays on the key step with its message", async () => {
    const f = fakes({});
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "key", rotated: false });
    const e: unknown = await f.signIn.key("not a key").catch((x: unknown) => x);
    expect(toErrorBody(e)).toEqual({ kind: "invalid_input", message: "not a key" });
    expect(f.log).not.toContain("logout");
    expect(await f.signIn.key(KEY)).toEqual({ step: "done", applied: 0, leftOut: 0 });
  });

  it("a pending key of this account is used", async () => {
    const f = fakes({ pendingKey: { client_id: ID, old_client_id: OTHER, key: KEY } });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "done", applied: 0, leftOut: 0 });
    expect(f.kv.has("pendingKey")).toBe(false);
  });

  it("a pending key kept by going local is used by a later sign-in to its account", async () => {
    // A rotation (OTHER → ID) whose commit came back unknown, a sign-out, then "Use on this device only".
    const pendingKey = { client_id: ID, old_client_id: OTHER, key: NEW_KEY };
    const f = fakes({ account: { email: EMAIL, clientId: OTHER, keyFormat: 2 }, encryptionKey: KEY, server: SERVER, lastClientId: OTHER, pendingKey }, { rightKey: NEW_KEY });
    await chooseLocalOnly(f.settings);
    expect(await deviceModeOf(f.settings)).toBe("local");
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "done", applied: 0, leftOut: 0 });
    expect(f.log).toContain("check new"); // the pending key, checked against the account
    expect(f.kv.get("encryptionKey")).toBe(NEW_KEY);
    expect(f.kv.has("pendingKey")).toBe(false);
    expect(await deviceModeOf(f.settings)).toBe("synced");
  });

  it("a stored key of the same client id is used", async () => {
    const f = fakes({ account: { email: EMAIL, clientId: ID, keyFormat: 2 }, encryptionKey: KEY, server: SERVER, lastClientId: ID });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "done", applied: 0, leftOut: 0 });
  });

  it("a stored key of another client id with the same email and server asks with rotated", async () => {
    const f = fakes({ account: { email: EMAIL, clientId: OTHER, keyFormat: 2 }, encryptionKey: WRONG, server: SERVER, lastClientId: OTHER });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "key", rotated: true });
  });

  // Rule 3: a new key.
  it("an empty account gets a new key and the words step", async () => {
    const f = fakes({}, { data: "no_data" });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "words", words: "words of the new key" });
    expect(f.kv.size).toBe(0);
    expect(await f.signIn.continue("words_saved")).toEqual({ step: "done", applied: 0, leftOut: 0 });
    expect(f.kv.get("encryptionKey")).toBe(NEW_KEY);
  });

  it("signup with confirmation stores everything but lastClientId", async () => {
    const f = fakes({}, { info: { email_confirmation: true } });
    expect(await f.signIn.signup(SERVER, EMAIL, "pw", null)).toEqual({ step: "words", words: "words of the new key" });
    expect(await f.signIn.continue("words_saved")).toEqual({ step: "unconfirmed" });
    expect(stored(f)).toEqual(["account", "encryptionKey", "lastEmail", "server", "session"]);
    expect(f.log.filter((l) => l.startsWith("put ")).at(-1)).toBe("put session");
    expect(f.log).not.toContain("logout");
  });

  // Rule 4: the key check.
  it("a new key meeting data fails and revokes the session", async () => {
    const f = fakes({}, { rightKey: KEY });
    await f.signIn.signup(SERVER, EMAIL, "pw", null);
    await expect(f.signIn.continue("words_saved")).rejects.toThrow("This account already has tasks: enter its 24 words or its key.");
    expect(f.log).toContain("logout");
    expect(f.kv.size).toBe(0);
  });

  it("wrong key keeps the session for another try", async () => {
    const f = fakes({});
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "key", rotated: false });
    await expect(f.signIn.key(WRONG)).rejects.toThrow("This key doesn't unlock this account's tasks.");
    expect(f.log).not.toContain("logout");
    expect(f.kv.size).toBe(0);
    expect(await f.signIn.key(KEY)).toEqual({ step: "done", applied: 0, leftOut: 0 });
  });

  // Rule 5: an unfinished upload elsewhere.
  it("an unfinished upload to another server asks to keep the server's tasks", async () => {
    const f = fakes({}, { pendingUpload: "https://old.example.com/sync" });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "upload_pending", server: "https://old.example.com/sync" });
    await expect(f.signIn.continue("Merge")).rejects.toThrow();
    expect(await f.signIn.continue("KeepRemote")).toEqual({ step: "done", applied: 0, leftOut: 0 });
    expect(f.log).toContain("join last=null mode=KeepRemote");
  });

  // Rule 6: the mode.
  it("the same account puts back what the server lost, without a question", async () => {
    const f = fakes({ account: { email: EMAIL, clientId: ID, keyFormat: 2 }, encryptionKey: KEY, server: SERVER, lastClientId: ID }, { data: "no_data" }, { joinSession: () => Promise.resolve({ putBack: 2, leftOut: 1 }) });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "done", applied: 0, leftOut: 1, putBack: 2 });
  });

  // The server was restored to before this device's key: the password is enough.
  const before = { account: { email: EMAIL, clientId: OTHER, keyFormat: 2 as const }, encryptionKey: KEY, server: SERVER, lastClientId: OTHER, serverRestored: true as const };

  it("a restored account is put back under this device's key", async () => {
    const f = fakes(before, { known: [ID, OTHER] });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toMatchObject({ step: "done" });
    expect(f.log).toContain(`put back right pw ${OTHER}`);
    expect(f.kv.get("lastClientId")).toBe(NEW_ID);
    expect(f.kv.get("encryptionKey")).toBe(KEY);
    expect(f.kv.has("serverRestored")).toBe(false);
  });

  it("only this device's own account from before is put back", async () => {
    // Never had it, or the tasks here are from yet another one: the key is asked for, or found to be the same.
    for (const [kv, known] of [
      [before, []],
      [{ ...before, account: { ...before.account, email: "b@example.test" } }, [ID]],
      [{ ...before, server: "https://other.example.com/sync" }, [ID]],
      [{ ...before, lastClientId: NEW_ID }, [ID]],
    ] as const) {
      const f = fakes(kv, { known: [...known] });
      await f.signIn.login(SERVER, EMAIL, "pw");
      expect(f.log.filter((l) => l.startsWith("put back"))).toEqual([]);
    }
  });

  it("an account that another device put back opens with the same key", async () => {
    const f = fakes(before);
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toMatchObject({ step: "done" });
    expect(f.log).toContain("rejoin");
  });

  it("a put-back that fails changes nothing here", async () => {
    const f = fakes(before, { known: [ID] }, { putBack: () => Promise.reject(err("sync_unreachable")) });
    await expect(f.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow();
    expect(f.log).toContain("logout");
    expect(f.kv.get("lastClientId")).toBe(OTHER);
  });

  it("a rotated account rejoins", async () => {
    const f = fakes({ account: { email: EMAIL, clientId: OTHER, keyFormat: 2 }, encryptionKey: WRONG, server: SERVER, lastClientId: OTHER });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(`words ${KEY}`)).toEqual({ step: "done", applied: 3, leftOut: 1 });
    expect(f.log).toContain("rejoin");
    expect(f.kv.get("account")).toEqual({ email: EMAIL, clientId: ID, keyFormat: 2 });
    expect(f.kv.get("lastClientId")).toBe(ID);
  });

  it("a device that synced here before is asked with rejoin recommended", async () => {
    const f = fakes({ server: SERVER, lastClientId: OTHER, mode: "local" });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: true, rejoin: true });
    expect(await f.signIn.continue("Merge")).toEqual({ step: "done", applied: 0, leftOut: 0 });
    expect(f.log).toContain(`join last=${OTHER} mode=Merge`);
  });

  it("a device that never synced is asked when the core says so, without rejoin", async () => {
    const f = fakes({}, { ask: true });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: false, rejoin: false });
    await expect(f.signIn.continue("Rejoin")).rejects.toThrow();
    expect(await f.signIn.continue("Merge")).toEqual({ step: "done", applied: 0, leftOut: 0 });
  });

  it("a device that synced another server is asked with rejoin offered, not recommended", async () => {
    const f = fakes({ server: "https://elsewhere.example/sync", lastClientId: OTHER, mode: "local" }, { ask: true });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: false, rejoin: true });
  });

  // Rule 7: join errors.
  it("a refused rejoin asks again without rejoin", async () => {
    const f = fakes({ server: SERVER, lastClientId: OTHER }, {}, { rejoin: () => Promise.reject(OTHER_TASKS) });
    await f.signIn.login(SERVER, EMAIL, "pw");
    await f.signIn.key(KEY);
    expect(await f.signIn.continue("Rejoin")).toEqual({ step: "question", recommendRejoin: false, rejoin: false });
    await expect(f.signIn.continue("Rejoin")).rejects.toThrow();
    expect(await f.signIn.continue("KeepLocal")).toEqual({ step: "done", applied: 0, leftOut: 0 });
  });

  it("a refused rejoin onto no tasks asks to upload", async () => {
    const f = fakes({ account: { email: EMAIL, clientId: OTHER, keyFormat: 2 }, encryptionKey: WRONG, server: SERVER, lastClientId: OTHER }, {}, {
      rejoin: () => Promise.reject(err("invalid_input", "no tasks", "no_tasks")),
    });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "upload" });
  });

  it("a join that needs a mode asks (rejoin only for a device that synced before)", async () => {
    const f = fakes({}, {}, { joinSession: () => Promise.reject(err("invalid_input", "x", "choose_join")) });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: false, rejoin: false });
  });

  it("a join to an account without tasks asks to upload", async () => {
    const f = fakes({}, {}, { joinSession: () => Promise.reject(err("unknown_account")) });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "upload" });
  });

  it("a history mismatch asks with rejoin recommended", async () => {
    const f = fakes({}, {}, { joinSession: () => Promise.reject(err("history_mismatch", "this server's history doesn't match this device's: gone")) });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: true, rejoin: true });
  });

  // Rule 8: success and failure.
  it("success stores the session last", async () => {
    const f = fakes({ pendingKey: { client_id: OTHER, old_client_id: ID, key: NEW_KEY }, server: SERVER, lastClientId: ID });
    // A pending key of another client id that isn't this account's (none was stored) stays.
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(await f.signIn.key(KEY)).toEqual({ step: "done", applied: 0, leftOut: 0 });
    const puts = f.log.filter((l) => l.startsWith("put "));
    expect(puts).toEqual(["put encryptionKey", "put account", "put lastClientId", "put lastEmail", "put server", "put session"]);
    expect(f.kv.has("pendingKey")).toBe(true);
  });

  it("a dropped pending key of this account is deleted on success", async () => {
    const f = fakes({
      account: { email: EMAIL, clientId: ID, keyFormat: 2 },
      encryptionKey: KEY,
      server: SERVER,
      lastClientId: ID,
      pendingKey: { client_id: OTHER, old_client_id: "44444444-4444-4444-8444-444444444444", key: NEW_KEY },
    });
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(f.kv.has("pendingKey")).toBe(false);
  });

  it("a failure stores nothing and revokes the session", async () => {
    const f = fakes({ mode: "local" }, {}, { joinSession: () => Promise.reject(err("storage", "storage error: disk full")) });
    await f.signIn.login(SERVER, EMAIL, "pw");
    await expect(f.signIn.key(KEY)).rejects.toThrow("storage error: disk full");
    expect(f.log).toContain("logout");
    expect(stored(f)).toEqual(["mode"]);
    // The sign-in is over: there is nothing to continue.
    await expect(f.signIn.key(KEY)).rejects.toThrow();
  });

  it("cancel revokes the session", async () => {
    const f = fakes({});
    await f.signIn.login(SERVER, EMAIL, "pw");
    await f.signIn.cancel();
    expect(f.log).toEqual(["login", "logout"]);
    expect(f.kv.size).toBe(0);
  });

  it("cancel during a join stores nothing", async () => {
    let finish = () => {};
    const f = fakes({}, {}, { joinSession: () => new Promise<PutBack>((resolve) => (finish = () => resolve({ putBack: 0, leftOut: 0 }))) });
    await f.signIn.login(SERVER, EMAIL, "pw");
    const step = f.signIn.key(KEY);
    await expect.poll(() => f.log.includes("check right")).toBe(true);
    await f.signIn.cancel();
    finish();
    await expect(step).rejects.toThrow("the sign-in was cancelled");
    expect(f.kv.size).toBe(0);
    expect(f.log.filter((l) => l === "logout")).toHaveLength(1);
  });

  it("a cancel while the session is being made ends the sign-in", async () => {
    let finish = () => {};
    let asked = false;
    const signed = { token: TOKEN, client_id: ID, key_format: 2 };
    const f = fakes({}, {}, {
      login: () => {
        asked = true;
        return new Promise((resolve) => (finish = () => resolve(signed)));
      },
    });
    const step = f.signIn.login(SERVER, EMAIL, "pw");
    await expect.poll(() => asked).toBe(true);
    await f.signIn.cancel();
    finish();
    await expect(step).rejects.toThrow("the sign-in was cancelled");
    expect(f.log).toEqual(["logout"]);
    expect(f.kv.size).toBe(0);
  });

  it("a cancel while a new sign-in revokes the one before ends the new one", async () => {
    let release = () => {};
    let holding = false;
    const f = fakes({}, {}, {
      logout: () => {
        if (holding) return Promise.resolve();
        holding = true;
        return new Promise<void>((resolve) => (release = resolve));
      },
    });
    expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "key", rotated: false });
    const step = f.signIn.login(SERVER, EMAIL, "pw"); // revokes the first sign-in's session: held
    await expect.poll(() => holding).toBe(true);
    await f.signIn.cancel();
    release();
    await expect(step).rejects.toThrow("the sign-in was cancelled");
    expect(f.kv.size).toBe(0);
  });

  it("a cancel while the sign-in is being stored stores no session", async () => {
    // The device's own account: the stored key, a sync (no question), then the store, whose same-account check reads
    // the server setting. That read is held until the cancel.
    const kv = memoryKv({ account: { email: EMAIL, clientId: ID, keyFormat: 2 }, encryptionKey: KEY, server: SERVER, lastClientId: ID });
    const get = kv.get;
    let finish = () => {};
    let held = false;
    kv.get = (name) => {
      if (name !== "server" || held) return get(name);
      held = true;
      return new Promise((resolve) => (finish = () => void get(name).then(resolve)));
    };
    const f = fakes({}, {}, { settings: createSettings(kv) });
    const step = f.signIn.login(SERVER, EMAIL, "pw");
    await expect.poll(() => held).toBe(true);
    await f.signIn.cancel();
    finish();
    await expect(step).rejects.toThrow("the sign-in was cancelled");
    expect(kv.data.has("session")).toBe(false);
    expect(f.log.filter((l) => l === "logout")).toHaveLength(1);
  });

  it("an unconfirmed or disabled account says so before the key step", async () => {
    const f = fakes({}, {}, {
      probeSession: () => Promise.resolve("refused"),
      me: () => Promise.reject(err("account", "disabled", "account_disabled")),
    });
    await expect(f.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow("This account is disabled. Ask the server's operator.");
    expect(f.log).toContain("logout");
    const g = fakes({}, {}, {
      probeSession: () => Promise.resolve("refused"),
      me: () => Promise.reject(err("email_unconfirmed", "Confirm your email to start syncing. Your tasks are safe on this device.")),
    });
    await expect(g.signIn.login(SERVER, EMAIL, "pw")).rejects.toThrow("Confirm your email to start syncing.");
    // Refused for another reason: the key step asks.
    const h = fakes({}, {}, { probeSession: () => Promise.resolve("refused") });
    expect(await h.signIn.login(SERVER, EMAIL, "pw")).toEqual({ step: "key", rotated: false });
  });

  it("a new sign-in revokes the one before", async () => {
    const f = fakes({});
    await f.signIn.login(SERVER, EMAIL, "pw");
    await f.signIn.login(SERVER, EMAIL, "pw");
    expect(f.log).toEqual(["login", "logout", "login"]);
  });
});

describe("changesAdded", () => {
  it("counts", () => {
    expect(changesAdded(1)).toBe("1 change from this device was added after the key change.");
    expect(changesAdded(3)).toBe("3 changes from this device were added after the key change.");
  });
  it("and says what was left out", () => {
    expect(changesReport({ applied: 0, leftOut: 0 })).toBeNull();
    expect(changesReport({ leftOut: 1 })).toBe("1 change from this device wasn't added: the account has a newer version, or deleted it.");
    expect(changesReport({ applied: 1, leftOut: 2 })).toBe(
      "1 change from this device was added after the key change. 2 changes from this device weren't added: the account has newer versions, or deleted them.",
    );
  });

  it("and says what the server got back", () => {
    expect(changesReport({ putBack: 1 })).toBe("The server was missing 1 change. This device put it back.");
    expect(changesReport({ putBack: 3 })).toBe("The server was missing 3 changes. This device put them back.");
  });

  // The cross-account question (the CLI's asks_about_other_account).
  describe("other account", () => {
    const UID_A = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const UID_B = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const synced = (over: Partial<SettingsMap> = {}): Partial<SettingsMap> => ({ lastUid: UID_A, lastEmail: "first@example.test", lastClientId: OTHER, ...over });
    const asked = { step: "other_account", other: "first@example.test", email: EMAIL };

    it("asks_when_local_tasks_last_synced_another_account", async () => {
      const f = fakes(synced(), { local: true, uid: UID_B });
      expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual(asked);
      // Nothing was probed, checked, uploaded or cleared, and nothing is stored.
      expect(f.log).toEqual(["login"]);
      expect(f.kv.get("lastUid")).toBe(UID_A);
    });

    it("says another account when no email is stored", async () => {
      const f = fakes({ lastUid: UID_A }, { local: true, uid: UID_B });
      expect(await f.signIn.login(SERVER, EMAIL, "pw")).toEqual({ ...asked, other: null });
    });

    it("add_local_continues_the_usual_path", async () => {
      const f = fakes(synced(), { local: true, uid: UID_B, ask: true });
      await f.signIn.login(SERVER, EMAIL, "pw");
      expect(await f.signIn.continue("add_local")).toEqual({ step: "key", rotated: false });
      expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: false, rejoin: true });
      expect(f.log).not.toContain("clear");
    });

    it("add_local to another account on the same server doesn't recommend rejoin", async () => {
      const f = fakes(synced({ server: SERVER, mode: "local" }), { local: true, uid: UID_B });
      await f.signIn.login(SERVER, EMAIL, "pw");
      await f.signIn.continue("add_local");
      expect(await f.signIn.key(KEY)).toEqual({ step: "question", recommendRejoin: false, rejoin: true });
    });

    it("remove_local_clears_before_joining", async () => {
      const f = fakes(synced(), { local: true, uid: UID_B });
      await f.signIn.login(SERVER, EMAIL, "pw");
      expect(await f.signIn.continue("remove_local")).toEqual({ step: "key", rotated: false });
      expect(f.log).not.toContain("clear"); // not before the key is verified
      expect(await f.signIn.key(KEY)).toEqual({ step: "done", applied: 0, leftOut: 0 });
      expect(f.log.indexOf("clear")).toBeGreaterThan(f.log.indexOf("check right"));
      expect(f.log.indexOf("clear")).toBeLessThan(f.log.findIndex((l) => l.startsWith("join")));
      expect(f.log).toContain("join last=null mode=null");
      expect(f.kv.get("lastUid")).toBe(UID_B);
      expect(f.kv.get("lastEmail")).toBe(EMAIL);
    });

    it("remove_local does not clear while an upload to another server is pending", async () => {
      const f = fakes(synced(), { local: true, uid: UID_B, pendingUpload: "https://elsewhere.example.com/sync" });
      await f.signIn.login(SERVER, EMAIL, "pw");
      await f.signIn.continue("remove_local");
      expect(await f.signIn.key(KEY)).toEqual({ step: "upload_pending", server: "https://elsewhere.example.com/sync" });
      expect(f.log).not.toContain("clear");
    });

    it("cancel_stores_nothing", async () => {
      const f = fakes(synced(), { local: true, uid: UID_B });
      await f.signIn.login(SERVER, EMAIL, "pw");
      await f.signIn.cancel();
      expect(f.log).toContain("logout");
      expect(f.log).not.toContain("clear");
      expect(stored(f)).toEqual(["lastClientId", "lastEmail", "lastUid"]);
    });

    it("no_question_after_a_key_replacement", async () => {
      // Same account (uid), new client id.
      const f = fakes(synced({ lastUid: UID_A }), { local: true, uid: UID_A });
      expect((await f.signIn.login(SERVER, EMAIL, "pw")).step).not.toBe("other_account");
    });

    it("no_question_for_a_never_synced_device", async () => {
      const f = fakes({}, { local: true, uid: UID_B });
      expect((await f.signIn.login(SERVER, EMAIL, "pw")).step).toBe("key");
    });

    it("no_question_without_local_data", async () => {
      const f = fakes(synced(), { local: false, uid: UID_B });
      expect((await f.signIn.login(SERVER, EMAIL, "pw")).step).toBe("key");
    });

    it("missing_uid_falls_back_to_last_client_id", async () => {
      // A 0.5 server sends no uid: a different last client id asks, the same one does not.
      const asks = fakes({ lastClientId: OTHER }, { local: true });
      expect((await asks.signIn.login(SERVER, EMAIL, "pw")).step).toBe("other_account");
      const same = fakes({ lastClientId: ID }, { local: true });
      expect((await same.signIn.login(SERVER, EMAIL, "pw")).step).not.toBe("other_account");
      // A stored uid with no uid from the server falls back the same way.
      const half = fakes({ lastUid: UID_A, lastClientId: OTHER }, { local: true });
      expect((await half.signIn.login(SERVER, EMAIL, "pw")).step).toBe("other_account");
    });

    it("missing_uid_same_email_and_server_does_not_ask", async () => {
      // A key replacement elsewhere changed the client id; the same email on the same server is the same account.
      const same = fakes({ lastClientId: OTHER, lastEmail: EMAIL.toUpperCase(), server: SERVER }, { local: true });
      expect((await same.signIn.login(SERVER, EMAIL, "pw")).step).not.toBe("other_account");
      const half = fakes({ lastUid: UID_A, lastClientId: OTHER, lastEmail: EMAIL, server: SERVER }, { local: true });
      expect((await half.signIn.login(SERVER, EMAIL, "pw")).step).not.toBe("other_account");
      // Another email, or another server, still asks.
      const email = fakes({ lastClientId: OTHER, lastEmail: "first@example.test", server: SERVER }, { local: true });
      expect((await email.signIn.login(SERVER, EMAIL, "pw")).step).toBe("other_account");
      const server = fakes({ lastClientId: OTHER, lastEmail: EMAIL, server: "https://elsewhere.example/sync" }, { local: true });
      expect((await server.signIn.login(SERVER, EMAIL, "pw")).step).toBe("other_account");
      // Uids known on both sides still decide.
      const uids = fakes({ lastUid: UID_A, lastClientId: OTHER, lastEmail: EMAIL, server: SERVER }, { local: true, uid: UID_B });
      expect((await uids.signIn.login(SERVER, EMAIL, "pw")).step).toBe("other_account");
    });

    it("a pairing code's key survives the question", async () => {
      const f = fakes(synced(), { local: true, uid: UID_B, ask: true });
      expect((await f.signIn.redeemCode("velvettasks://pair?x")).step).toBe("other_account");
      expect(await f.signIn.continue("add_local")).toEqual({ step: "question", recommendRejoin: false, rejoin: true });
    });

    it("stores lastUid and lastEmail only when the sign-in completes", async () => {
      const f = fakes({}, { uid: UID_B });
      await f.signIn.login(SERVER, EMAIL, "pw");
      expect(stored(f)).toEqual([]);
      await f.signIn.key(KEY);
      expect(f.kv.get("lastUid")).toBe(UID_B);
      expect(f.kv.get("lastEmail")).toBe(EMAIL);
    });
  });
});
