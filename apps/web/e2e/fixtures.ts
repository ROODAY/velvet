import { test as base, expect, type Page } from "@playwright/test";
import { execFile, spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const repoRoot = path.resolve(import.meta.dirname, "../../..");

export const syncPort = process.env.PRIO_SYNC_PORT ?? "8080";
export const syncTarget = process.env.PRIO_SYNC_TARGET ?? `http://127.0.0.1:${syncPort}`;

async function reachable(url: string): Promise<boolean> {
  try {
    await fetch(url, { signal: AbortSignal.timeout(1500) });
    return true; // any HTTP answer counts
  } catch {
    return false;
  }
}

function syncServerBin(): string {
  if (process.env.PRIO_SYNC_BIN) return process.env.PRIO_SYNC_BIN;
  const exe = process.platform === "win32" ? "taskchampion-sync-server.exe" : "taskchampion-sync-server";
  const cargo = path.join(homedir(), ".cargo", "bin", exe);
  return existsSync(cargo) ? cargo : exe;
}

function cliBin(): string {
  if (process.env.PRIO_CLI_BIN) return path.resolve(repoRoot, process.env.PRIO_CLI_BIN);
  const base = path.join(repoRoot, "target", "debug", "prio");
  return existsSync(base + ".exe") ? base + ".exe" : base;
}

/** A taskchampion-sync-server on `127.0.0.1:<port>` with a temp data dir; `stop` kills it and removes the dir. */
export async function spawnSyncServer(port: string): Promise<{ url: string; stop(): Promise<void> }> {
  const url = `http://127.0.0.1:${port}`;
  const dir = mkdtempSync(path.join(tmpdir(), "prio-tcss-"));
  const proc = spawn(syncServerBin(), ["--listen", `127.0.0.1:${port}`, "--data-dir", dir], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  let stderr = "";
  proc.stderr.on("data", (d: Buffer) => (stderr += d.toString()));
  let dead: string | null = null;
  const exited = new Promise<void>((resolve) => {
    proc.once("error", (e) => {
      dead = `failed to spawn: ${e.message}`;
      resolve();
    });
    proc.once("exit", (code) => {
      dead = `exited with code ${code}`;
      resolve();
    });
  });
  const stop = async () => {
    proc.kill();
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([exited, new Promise((r) => (timer = setTimeout(r, 5000)))]);
    clearTimeout(timer);
    rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
  };
  let up = false;
  for (let i = 0; i < 50 && !up && dead === null; i++) {
    up = await reachable(url);
    if (!up) await new Promise((r) => setTimeout(r, 200));
  }
  if (!up) {
    await stop();
    throw new Error(`sync server did not start on ${url} (${dead ?? "timeout"}): ${stderr}`);
  }
  return { url, stop };
}

/** A port that was free a moment ago. */
export function freePort(): Promise<string> {
  return new Promise((resolve, reject) => {
    const srv = createServer();
    srv.once("error", reject);
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      srv.close(() => (addr && typeof addr === "object" ? resolve(String(addr.port)) : reject(new Error("no port"))));
    });
  });
}

export type Cli = (args: string[], opts?: { key?: string }) => Promise<string>;

type Fixtures = {
  /** A new browser context with one page, pointed at the app with the test hook on. */
  freshPage: Page;
  /** Runs the prio CLI against a temp data dir (one per test); `key` is passed on stdin to `key-set -`. */
  cli: Cli;
};

type WorkerFixtures = { syncServer: string };

export const test = base.extend<Fixtures, WorkerFixtures>({
  syncServer: [
    // eslint-disable-next-line no-empty-pattern
    async ({}, use) => {
      const own = (await reachable(syncTarget)) ? null : await spawnSyncServer(syncPort);
      try {
        await use(syncTarget);
      } finally {
        await own?.stop();
      }
    },
    { scope: "worker", auto: true },
  ],

  freshPage: async ({ browser, syncServer }, use) => {
    void syncServer;
    const context = await browser.newContext();
    const page = await context.newPage();
    page.on("pageerror", (e) => console.log("[pageerror]", e.message));
    await use(page);
    await context.close();
  },

  cli: async ({ syncServer }, use) => {
    void syncServer;
    const data = mkdtempSync(path.join(tmpdir(), "prio-cli-"));
    const run: Cli = async (args, opts) => {
      const child = execFileAsync(cliBin(), ["--data", data, ...args], {
        encoding: "utf8",
        env: Object.fromEntries(Object.entries(process.env).filter(([k]) => k !== "PRIO_SYNC_KEY" && k !== "PRIO_DATA")),
      });
      if (opts?.key !== undefined) child.child.stdin?.end(opts.key);
      else child.child.stdin?.end();
      const { stdout } = await child;
      return stdout;
    };
    await use(run);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  },
});

export { expect };

/**
 * Opens the app with the test hook and waits for the engine and the board.
 * Unless `paired: false`, a fresh sync key for this test's sync server is stored first (when the browser has none),
 * so the app shows the board and not the welcome screen. Onboarding tests pass `paired: false`.
 */
export async function openApp(page: Page, opts: { paired?: boolean } = {}): Promise<void> {
  await page.goto("/?test=1");
  await page.waitForFunction(() => window.__prio !== undefined, null, { timeout: 30_000 });
  if (opts.paired === false) return;
  await page.evaluate(async () => {
    const prio = window.__prio!;
    if ((await prio.call({ op: "keyInfo" })) !== null) return;
    const key = await prio.call<string>({ op: "generateKey" });
    await prio.call({ op: "setKey", key });
  });
  // The engine can be ready before the app has rendered its lists. Until then the sidebar is still growing (its
  // "Create new list" button moves down when the rows arrive, so a click can miss it) and the board is a placeholder
  // that is replaced by the real one: wait for both.
  await page.getByRole("navigation", { name: "Sidebar" }).getByRole("listitem").first().waitFor();
  await page.getByTestId("list-card").first().waitFor();
}
