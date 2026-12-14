// The live channel: while a tab is visible, the engine worker holds an event stream from the server and syncs on each
// event, so a change made elsewhere shows within seconds without the 60 s timer or a focus change. None of these tests
// moves the sync by hand (no `testTick`, no `sync` call) after the setup. The stream's requests belong to the
// SharedWorker, which Playwright can't see: streams are counted from velvet-server's own log (`openStreams`).
import type { Page } from "@playwright/test";
import type { SessionInfo, SignInStep } from "../src/engine/rpc";
import { type Cli, type VelvetServer, cliJoin, expect, openApp, openStreams, streamAccounts, test } from "./fixtures";

let server: VelvetServer;

test.beforeEach(({ sharedServer }) => {
  test.skip(sharedServer.server === null, "needs the server's log (not available with VELVET_SYNC_TARGET)");
  server = sharedServer.server!;
});

const titles = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => n.task.title);
  });
const status = (page: Page) => page.evaluate(() => window.__velvet!.syncState.status);

/** Signs the browser up, and returns the account's id (as the server logs it) once its stream is open. */
async function signedUpWithStream(page: Page): Promise<string> {
  const mark = server.log().length;
  await openApp(page);
  let account = "";
  await expect
    .poll(() => (account = streamAccounts(server.log().slice(mark))[0] ?? ""), { message: "the stream opens", timeout: 15_000 })
    .not.toBe("");
  return account;
}

const streams = (account: string, from = 0) => openStreams(server.log().slice(from), account);

/** Hides or shows the page as the browser does: its visibility state and the event the app listens to. */
function setVisible(page: Page, visible: boolean) {
  return page.evaluate((v) => {
    Object.defineProperty(document, "visibilityState", { value: v ? "visible" : "hidden", configurable: true });
    document.dispatchEvent(new Event("visibilitychange"));
  }, visible);
}

async function pairedDevice(a: Page): Promise<Page> {
  const code = await a.evaluate(() => window.__velvet!.call<{ code: string }>({ op: "pairCode" }).then((r) => r.code));
  const b = await (await a.context().browser()!.newContext()).newPage();
  await openApp(b, { paired: false });
  const step = await b.evaluate((c) => window.__velvet!.call<SignInStep>({ op: "redeemCode", code: c }), code);
  expect(step.step).toBe("done");
  return b;
}

/**
 * The server sends one event per stream at most every 5 s (a change inside that window is announced when it ends), so a
 * test of the delay waits out the window the join's own upload opened, then adds from the CLI.
 */
const addByCli = async (cli: Cli, title: string) => {
  await new Promise((r) => setTimeout(r, 5500));
  await cli(["add", title]);
  await cli(["sync"]);
};

test("a change from the CLI shows in an open tab within 3 s", async ({ freshPage: page, cli }) => {
  const account = await signedUpWithStream(page);
  await cliJoin(page, cli);
  await addByCli(cli, "From the CLI");
  await expect.poll(() => titles(page), { timeout: 3000 }).toContain("From the CLI");
  expect(streams(account)).toBe(1);
});

test("a revoked tab shows signed out within 3 s", async ({ freshPage: a }) => {
  await signedUpWithStream(a);
  const b = await pairedDevice(a);
  try {
    const sessions = await b.evaluate(() => window.__velvet!.call<SessionInfo[]>({ op: "sessions" }));
    const first = sessions.filter((s) => s.kind === "device" && !s.current);
    expect(first).toHaveLength(1);
    await b.evaluate((id) => window.__velvet!.call({ op: "revokeSession", sessionId: id }), first[0]!.id);
    await expect.poll(() => status(a), { timeout: 3000 }).toBe("signed_out");
  } finally {
    await b.context().close();
  }
});

test("hiding every tab closes the stream, showing one reopens it", async ({ freshPage: one }) => {
  const account = await signedUpWithStream(one);
  const two = await one.context().newPage();
  await openApp(two);
  // Both tabs share one worker, so one stream.
  await expect.poll(() => streams(account)).toBe(1);

  await setVisible(one, false);
  // One tab is still visible.
  await new Promise((r) => setTimeout(r, 1500));
  expect(streams(account)).toBe(1);

  await setVisible(two, false);
  await expect.poll(() => streams(account), { timeout: 5000 }).toBe(0);

  const from = server.log().length;
  await setVisible(one, true);
  await expect.poll(() => streams(account, from), { timeout: 5000 }).toBe(1);
});

test("after the server restarts the tab reconnects and still gets events", async ({ freshPage: page, cli, browserName }) => {
  // About 70 s (see below): one browser is enough, the reconnect code is the same in all of them.
  test.skip(browserName !== "chromium", "slow; chromium only");
  // The dev proxy this test runs behind doesn't pass on that the server died, so the worker notices by the silence of
  // the stream (60 s without even a keep-alive) and then reconnects.
  test.setTimeout(180_000);
  await signedUpWithStream(page);
  await cliJoin(page, cli);
  await server.restart();
  const from = server.log().length;
  let account = "";
  await expect.poll(() => (account = streamAccounts(server.log().slice(from))[0] ?? ""), { timeout: 100_000 }).not.toBe("");
  await addByCli(cli, "After the restart");
  await expect.poll(() => titles(page), { timeout: 3000 }).toContain("After the restart");
  expect(streams(account, from)).toBe(1);
});
