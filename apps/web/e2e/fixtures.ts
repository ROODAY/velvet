import { test as base, expect, type Page } from "@playwright/test";
import { execFile, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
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
      let child: ChildProcess | undefined;
      let dir: string | undefined;
      if (!(await reachable(syncTarget))) {
        dir = mkdtempSync(path.join(tmpdir(), "prio-tcss-"));
        child = spawn(syncServerBin(), ["--listen", `127.0.0.1:${syncPort}`, "--data-dir", dir], {
          stdio: "ignore",
        });
        const failed = new Promise<never>((_, reject) => child!.once("error", reject));
        const up = (async () => {
          for (let i = 0; i < 50; i++) {
            if (await reachable(syncTarget)) return;
            await new Promise((r) => setTimeout(r, 200));
          }
          throw new Error(`sync server did not start on ${syncTarget}`);
        })();
        await Promise.race([up, failed]);
      }
      await use(syncTarget);
      child?.kill();
      if (dir) rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
    },
    { scope: "worker" },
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

/** Opens the app with the test hook and waits for the engine. */
export async function openApp(page: Page): Promise<void> {
  await page.goto("/?test=1");
  await page.waitForFunction(() => window.__prio !== undefined, null, { timeout: 30_000 });
}
