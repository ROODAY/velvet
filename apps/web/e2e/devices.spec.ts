// Settings → Account and devices → Devices: the session list with revoke, setup codes for another device, agent tokens,
// and the CLI set up with a setup code.
import type { Browser, Locator, Page } from "@playwright/test";
import type { Command } from "../src/core/generated/Command";
import type { AccountState, SessionInfo, SignInStep, SyncState } from "../src/engine/rpc";
import { randomUUID } from "node:crypto";
import { TEST_PASSWORD, cliJoin, expect, freePort, openApp, routeSync, signUp, spawnVelvetServer, test } from "./fixtures";
import { startSmtpSink } from "./smtpSink";

const PAIR_WARNING = "Anyone with this code can sign in as you and read your tasks for the next 10 minutes. Don't share it or screenshot it.";
const PAIR_SCOPE = "A token with pair can set up devices, which is as strong as a device.";

// Every console line of every page of the current test (page and engine worker), checked after each test: none may
// carry a token, a key, a password or a setup code (as in account-settings.spec.ts).
let consoleLines: string[] = [];
// The secrets the current test handled: the password, setup codes, agent tokens.
let secrets: string[] = [];
const KEY_LIKE = /[A-Za-z0-9_-]{43}/;

function watchConsole(page: Page) {
  void page.addInitScript(() => {
    delete (window as unknown as { SharedWorker?: unknown }).SharedWorker;
  });
  page.on("console", (m) => consoleLines.push(m.text()));
  page.on("worker", (w) => w.on("console", (m) => consoleLines.push(m.text())));
  page.on("pageerror", (e) => {
    consoleLines.push(e.message);
    console.log("[pageerror]", e.message);
  });
}

const leaks = () => consoleLines.filter((l) => KEY_LIKE.test(l) || /velvettasks:\/\/pair/.test(l) || secrets.some((x) => l.includes(x)));

test.beforeEach(async ({ freshPage }) => {
  consoleLines = [];
  secrets = [TEST_PASSWORD];
  watchConsole(freshPage);
});

test.afterEach(() => {
  expect(leaks()).toEqual([]);
});

async function newPage(browser: Browser): Promise<Page> {
  const page = await (await browser.newContext()).newPage();
  watchConsole(page);
  return page;
}

const add = (page: Page, title: string) => {
  const command: Command = { AddTask: { list: "MyTasks", parent: null, title, details: "", when: null, deadline: null, starred: false, repeat: null } };
  return page.evaluate((c) => window.__velvet!.call({ op: "exec", command: c }), command);
};
const sync = (page: Page) => page.evaluate(() => window.__velvet!.call<SyncState>({ op: "sync" }));
const account = (page: Page) => page.evaluate(() => window.__velvet!.call<AccountState>({ op: "account" }));
const sessions = (page: Page) => page.evaluate(() => window.__velvet!.call<SessionInfo[]>({ op: "sessions" }));
const taskTitle = (page: Page, text: string) => page.getByTestId("task-title").filter({ hasText: new RegExp(`^${text}$`) });
const titles = (page: Page) =>
  page.evaluate(async () => {
    const v = await window.__velvet!.call<{ open: { task: { title: string } }[] }>({ op: "listView", key: "MyTasks" });
    return v.open.map((n) => n.task.title);
  });

async function openAccount(page: Page): Promise<Locator> {
  await page.getByRole("button", { name: "Settings" }).click();
  const settings = page.getByRole("dialog", { name: "Settings" });
  await settings.getByRole("button", { name: "Account and devices" }).click();
  const dialog = page.getByRole("dialog", { name: "Account and devices" });
  await expect(dialog).toBeVisible();
  return dialog;
}

const deviceRows = (dialog: Locator) => dialog.getByRole("list", { name: "Devices and tokens" }).getByRole("listitem");

/** Signed up, with a synced task. */
async function signedUpWithTask(page: Page, task: string): Promise<void> {
  await openApp(page, { paired: false });
  await signUp(page);
  await page.getByTestId("list-card").first().waitFor();
  await add(page, task);
  expect((await sync(page)).status).toBe("idle");
}

/** A second device on `a`'s account, set up with a setup code. */
async function pairedDevice(a: Page): Promise<Page> {
  const code = await a.evaluate(() => window.__velvet!.call<{ code: string }>({ op: "pairCode" }).then((r) => r.code));
  secrets.push(code);
  const b = await newPage(a.context().browser()!);
  await openApp(b, { paired: false });
  const step = await b.evaluate((c) => window.__velvet!.call<SignInStep>({ op: "redeemCode", code: c }), code);
  expect(step.step).toBe("done");
  await b.getByTestId("list-card").first().waitFor();
  return b;
}

test("devices lists this browser and another, and revoke signs the other out", async ({ freshPage: a }) => {
  await signedUpWithTask(a, "Shared");
  const b = await pairedDevice(a);
  try {
    const other = (await sessions(b)).find((s) => s.current)!;
    const dialog = await openAccount(a);
    const rows = deviceRows(dialog);
    await expect(rows).toHaveCount(2);
    const mine = rows.filter({ hasText: "This device" });
    await expect(mine).toHaveCount(1);
    await expect(mine).toContainText(other.name);
    await expect(mine).toContainText("Device");
    await expect(mine).toContainText(/Last used just now/);
    await expect(mine).toContainText(/Created \w{3} \d{1,2}, \d{4}/);
    // The current row has no Revoke: signing out is in Account.
    await expect(mine.getByRole("button", { name: "Revoke" })).toHaveCount(0);

    const theirs = rows.filter({ hasNotText: "This device" });
    await expect(theirs).toContainText(other.name);
    await theirs.getByRole("button", { name: "Revoke" }).click();
    const confirm = a.getByRole("dialog", { name: `Sign ${other.name} out?` });
    await expect(confirm).toBeVisible();
    // Cancel keeps it.
    await confirm.getByRole("button", { name: "Cancel" }).click();
    await expect(rows).toHaveCount(2);

    await theirs.getByRole("button", { name: "Revoke" }).click();
    await confirm.getByRole("button", { name: "Sign out" }).click();
    await expect(confirm).toBeHidden();
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText("This device");

    expect((await sync(b)).status).toBe("signed_out");
    expect((await sync(a)).status).toBe("idle");
  } finally {
    await b.context().close();
  }
});

test("setup code renders a QR and a code that sets up another browser", async ({ freshPage: a, browserName }) => {
  if (browserName === "chromium") await a.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await signedUpWithTask(a, "From the first");
  const dialog = await openAccount(a);
  const setup = dialog.getByRole("region", { name: "Set up another device" });
  await setup.getByRole("button", { name: "Show a setup code" }).click();

  const field = setup.getByRole("textbox", { name: "Setup code" });
  await expect(field).toHaveValue(/^velvettasks:\/\/pair\?/);
  const code = await field.inputValue();
  secrets.push(code);
  await expect(field).toHaveAttribute("readonly", "");
  const qr = setup.getByRole("img", { name: "QR code of the setup code" });
  await expect(qr).toBeVisible();
  expect(await qr.evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth > 0)).toBe(true);
  expect((await qr.boundingBox())?.width).toBeCloseTo(220, 0);
  await expect(setup.getByText(PAIR_WARNING)).toBeVisible();
  await expect(setup.getByText("Expires in 10 minutes")).toBeVisible();
  await expect(setup.getByRole("button", { name: "Show a setup code" })).toHaveCount(0);

  await setup.getByRole("button", { name: "Copy" }).click();
  await expect(setup.getByRole("button", { name: "Copied" })).toBeVisible();
  if (browserName === "chromium") expect(await a.evaluate(() => navigator.clipboard.readText())).toBe(code);

  // The code sets up another browser, with no password or key.
  const b = await newPage(a.context().browser()!);
  try {
    await openApp(b, { paired: false });
    const step = await b.evaluate((c) => window.__velvet!.call<SignInStep>({ op: "redeemCode", code: c }), code);
    expect(step.step).toBe("done");
    await expect(taskTitle(b, "From the first")).toBeVisible({ timeout: 15_000 });
  } finally {
    await b.context().close();
  }

  // Hide drops the code; the list shows the new device.
  await setup.getByRole("button", { name: "Hide" }).click();
  await expect(field).toHaveCount(0);
  await expect(qr).toHaveCount(0);
  await expect(setup.getByRole("button", { name: "Show a setup code" })).toBeVisible();
  await expect(deviceRows(dialog)).toHaveCount(2);

  // Closing the dialog drops it too: it opens without a code.
  await setup.getByRole("button", { name: "Show a setup code" }).click();
  const second = await field.inputValue();
  secrets.push(second);
  expect(second).not.toBe(code);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toBeHidden();
  await a.getByRole("dialog", { name: "Settings" }).getByRole("button", { name: "Account and devices" }).click();
  await expect(a.getByRole("dialog", { name: "Account and devices" }).getByRole("button", { name: "Show a setup code" })).toBeVisible();
  await expect(a.getByRole("textbox", { name: "Setup code" })).toHaveCount(0);
});

test("the setup code expires", async ({ freshPage: page }) => {
  // The countdown runs in the page from the code's expiry: the page's clock moves it on.
  await page.clock.install();
  await signedUpWithTask(page, "Clocked");
  const dialog = await openAccount(page);
  const setup = dialog.getByRole("region", { name: "Set up another device" });
  await setup.getByRole("button", { name: "Show a setup code" }).click();
  const field = setup.getByRole("textbox", { name: "Setup code" });
  secrets.push(await field.inputValue());
  await expect(setup.getByText("Expires in 10 minutes")).toBeVisible();

  await page.clock.fastForward("05:00");
  await expect(setup.getByText("Expires in 5 minutes")).toBeVisible();
  await page.clock.fastForward("05:00");
  await expect(setup.getByText("This code has expired.")).toBeVisible();
  await expect(field).toHaveCount(0);
  await expect(setup.getByRole("img", { name: "QR code of the setup code" })).toHaveCount(0);
  await expect(setup.getByText(PAIR_WARNING)).toHaveCount(0);
  await expect(setup.getByRole("button", { name: "Show a setup code" })).toBeVisible();
});

test("a token is shown once with its settings", async ({ freshPage: page }) => {
  await signedUpWithTask(page, "Agent's");
  const { clientId, keyFormat } = (await account(page))!;
  const dialog = await openAccount(page);
  await dialog.getByRole("button", { name: "Create token" }).click();
  const create = page.getByRole("dialog", { name: "Create token" });
  const name = create.getByRole("textbox", { name: "Name" });
  const submit = create.getByRole("button", { name: "Create", exact: true });

  // A name of 1 to 100 characters.
  await expect(submit).toBeDisabled();
  await name.fill("x".repeat(101));
  await expect(submit).toBeDisabled();
  await name.fill("   ");
  await expect(submit).toBeDisabled();
  await name.fill("claude on desktop");
  await expect(submit).toBeEnabled();

  // sync is always on; each scope has its line, pair the pair-scope sentence.
  const syncBox = create.getByRole("checkbox", { name: /^sync\b/ });
  await expect(syncBox).toBeChecked();
  await expect(syncBox).toBeDisabled();
  for (const scope of ["account:read", "devices:write", "tokens:write", "pair"]) {
    await expect(create.getByRole("checkbox", { name: new RegExp(`^${scope}\\b`) })).not.toBeChecked();
  }
  await expect(create.getByText(PAIR_SCOPE)).toBeVisible();
  await create.getByRole("checkbox", { name: /^account:read\b/ }).check();
  await create.getByRole("checkbox", { name: /^pair\b/ }).check();
  await expect(create.getByRole("radio", { name: "No expiry" })).toBeChecked();
  await submit.click();

  const tokenField = create.getByRole("textbox", { name: "Token" });
  await expect(tokenField).toHaveValue(/\S{20,}/);
  const token = await tokenField.inputValue();
  secrets.push(token);
  const env = create.getByRole("textbox", { name: "Agent settings" });
  const origin = new URL(page.url()).origin;
  await expect(env).toHaveValue(`VELVET_SERVER=${origin}/sync\nVELVET_TOKEN=${token}\nVELVET_CLIENT_ID=${clientId}\nVELVET_KEY_FORMAT=${keyFormat}`);
  await expect(create.getByText("The agent also needs your encryption key as VELVET_KEY.")).toBeVisible();
  await expect(create.getByText("This token can't be shown again after you close this.")).toBeVisible();
  await create.getByRole("button", { name: "Done" }).click();
  await expect(create).toBeHidden();

  // The list has it, with its scopes and expiry; a new token starts empty.
  const rows = deviceRows(dialog);
  await expect(rows).toHaveCount(2);
  const row = rows.filter({ hasText: "claude on desktop" });
  await expect(row).toContainText("Token");
  await expect(row).toContainText("sync, account:read, pair");
  await expect(row).toContainText("Never expires");
  await dialog.getByRole("button", { name: "Create token" }).click();
  await expect(name).toHaveValue("");
  await expect(create.getByRole("textbox", { name: "Token" })).toHaveCount(0);

  // A dated one works through that day: it expires as the next one starts. Today is the earliest.
  const ymdOf = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  await name.fill("dated agent");
  await create.getByRole("radio", { name: "A date" }).check();
  const dateField = create.getByLabel("Expiry date");
  await expect(dateField).toHaveAttribute("min", ymdOf(new Date()));
  await expect(create.getByText("It works through this day.")).toBeVisible();
  const day = new Date(Date.now() + 40 * 86_400_000);
  await dateField.fill(ymdOf(day));
  await submit.click();
  secrets.push(await create.getByRole("textbox", { name: "Token" }).inputValue());
  await create.getByRole("button", { name: "Done" }).click();
  const end = new Date(day.getFullYear(), day.getMonth(), day.getDate() + 1);
  const label = `Expires ${end.toLocaleDateString("en-US", { month: "short", day: "numeric", year: "numeric" })}, 12:00 AM`;
  await expect(rows.filter({ hasText: "dated agent" })).toContainText(label);
  const created = (await sessions(page)).find((s) => s.name === "dated agent")!;
  expect(created.expires_ms).toBe(end.getTime());

  // 30 days.
  await dialog.getByRole("button", { name: "Create token" }).click();
  await name.fill("monthly agent");
  await create.getByRole("radio", { name: "30 days" }).check();
  await submit.click();
  secrets.push(await create.getByRole("textbox", { name: "Token" }).inputValue());
  await create.getByRole("button", { name: "Done" }).click();
  const monthly = (await sessions(page)).find((s) => s.name === "monthly agent")!;
  expect(Math.abs(monthly.expires_ms! - (Date.now() + 30 * 86_400_000))).toBeLessThan(120_000);
  await expect(rows.filter({ hasText: "monthly agent" })).toContainText(/Expires \w{3} \d{1,2}, \d{4}, \d{1,2}:\d{2} [AP]M/);

  // A token is revoked like a device.
  await rows.filter({ hasText: "claude on desktop" }).getByRole("button", { name: "Revoke" }).click();
  await page.getByRole("dialog", { name: "Sign claude on desktop out?" }).getByRole("button", { name: "Sign out" }).click();
  await expect(rows.filter({ hasText: "claude on desktop" })).toHaveCount(0);
  await expect(rows).toHaveCount(3);
});

test("the CLI joins with a setup code and syncs both ways", async ({ freshPage: page, cli }) => {
  await signedUpWithTask(page, "From page");
  secrets.push(await cliJoin(page, cli));
  const shown = JSON.parse(await cli(["--json", "show"])) as { open: { task: { title: string } }[] };
  expect(shown.open.map((n) => n.task.title)).toContain("From page");

  await cli(["add", "From CLI"]);
  await cli(["sync"]);
  expect((await sync(page)).status).toBe("idle");
  await expect.poll(() => titles(page), { timeout: 10_000 }).toContain("From CLI");
});

test("an unconfirmed account can't add devices or tokens yet", async ({ freshPage: page }) => {
  const sink = await startSmtpSink();
  const server = await spawnVelvetServer(await freePort(), { SMTP_URL: `smtp://127.0.0.1:${sink.port}`, SMTP_FROM: "Velvet <velvet@example.test>" });
  try {
    await routeSync(page, server.url);
    await openApp(page, { paired: false });
    const email = `t-${randomUUID()}@example.test`;
    const last = await page.evaluate(
      async ({ email, password }) => {
        const velvet = window.__velvet!;
        let step = await velvet.call<SignInStep>({ op: "signup", server: `${location.origin}/sync`, email, password, invite: null });
        while (step.step === "words") step = await velvet.call<SignInStep>({ op: "signInContinue", choice: "words_saved" });
        return step.step;
      },
      { email, password: TEST_PASSWORD },
    );
    expect(last).toBe("unconfirmed");
    await page.getByTestId("list-card").first().waitFor();
    const dialog = await openAccount(page);
    await expect(dialog.getByText("(not confirmed)")).toBeVisible();
    await expect(dialog.getByText("Confirm your email to add devices and tokens.")).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Show a setup code" })).toBeDisabled();
    await expect(dialog.getByRole("button", { name: "Create token" })).toBeDisabled();
    await expect(dialog.getByRole("alert")).toHaveCount(0);
  } finally {
    await server.stop();
    await sink.stop();
  }
});
