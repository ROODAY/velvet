// The pages the server's emailed links open: #/reset, #/verify and #/signup.
import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import type { AccountState, SignInStep, SyncState } from "../src/engine/rpc";
import { TEST_PASSWORD, expect, freePort, openApp, velvetAdmin, routeSync, signUp, spawnVelvetServer, test } from "./fixtures";
import { messageText, startSmtpSink } from "./smtpSink";

const account = (page: Page) => page.evaluate(() => window.__velvet!.call<AccountState>({ op: "account" }));
const board = (page: Page) => page.getByTestId("list-card").first();
const newEmail = () => `t-${randomUUID()}@example.test`;

/** Opens the app at a link's hash (`#/…`) and waits for the engine. */
async function openLink(page: Page, hash: string) {
  await page.goto(`/?test=1${hash}`);
  await page.waitForFunction(() => window.__velvet !== undefined, null, { timeout: 30_000 });
}

/** The `#/…` part of the first link in `text` that names `page`. */
function linkHash(text: string, page: "verify" | "reset" | "signup"): string {
  const m = new RegExp(`#/${page}\\?[A-Za-z0-9_=&%.-]+`).exec(text);
  if (m === null) throw new Error(`no #/${page} link in: ${text}`);
  return m[0];
}

const login = (page: Page, email: string, password: string) =>
  page.evaluate(({ email, password }) => window.__velvet!.call<SignInStep>({ op: "login", server: `${location.origin}/sync`, email, password }), { email, password });

test("reset link sets a password", async ({ freshPage: page, sharedServer }) => {
  test.skip(sharedServer.dataDir === null, "needs the server's data dir (not available with VELVET_SYNC_TARGET)");
  await openApp(page, { paired: false });
  const { email } = await signUp(page);
  const hash = linkHash(await velvetAdmin(sharedServer.dataDir!, ["reset-link", email]), "reset");

  const other = await (await page.context().browser()!.newContext()).newPage();
  try {
    await openLink(other, hash);
    const next = "a different long password for the test";
    await other.getByLabel("New password", { exact: true }).fill(next);
    await other.getByRole("button", { name: "Set password" }).click();
    await expect(other.getByText("Your password is set. Sign in with it on each device.")).toBeVisible();
    // The used token left the URL: a reload doesn't send it again ("invalid or has expired").
    expect(new URL(other.url()).hash).toBe("");
    await other.reload();
    await expect(other.getByRole("heading", { name: "Welcome to Velvet" })).toBeVisible();
    await expect(other.getByText("This link is invalid or has expired.")).toHaveCount(0);

    // The new password signs in; the old one doesn't.
    await expect(login(other, email, TEST_PASSWORD)).rejects.toThrow();
    await login(other, email, next); // resolves: the new password signs in
    await other.evaluate(() => window.__velvet!.call({ op: "signInCancel" }));
  } finally {
    await other.context().close();
  }
});

test("an invalid verify link says so", async ({ freshPage: page }) => {
  await openLink(page, "#/verify?token=not-a-real-token");
  await expect(page.getByText("This link is invalid or has expired.")).toBeVisible();
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("heading", { name: "Welcome to Velvet" })).toBeVisible();
});

test("signup link prefills the invite", async ({ freshPage: page }) => {
  const env = { SIGNUP: "invite" };
  const server = await spawnVelvetServer(await freePort(), env);
  try {
    const hash = linkHash(await velvetAdmin(server.dataDir, ["invite"], env), "signup");
    const invite = new URLSearchParams(hash.slice(hash.indexOf("?"))).get("invite");
    expect(invite).toBeTruthy();
    await routeSync(page, server.url);
    await openLink(page, hash);
    await expect(page.getByRole("textbox", { name: "Invite code" })).toHaveValue(invite!);
    const email = newEmail();
    await page.getByRole("textbox", { name: "Email" }).fill(email);
    await page.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await page.getByRole("button", { name: "Create account" }).click();
    await page.getByRole("checkbox", { name: "I've saved them" }).check();
    await page.getByRole("button", { name: "Continue" }).click();
    await expect(board(page)).toBeVisible();
    expect(await account(page)).toMatchObject({ email, signedIn: true });
    expect(new URL(page.url()).hash).toBe("");
  } finally {
    await server.stop();
  }
});

test("verify link confirms the address", async ({ freshPage: page }) => {
  const sink = await startSmtpSink();
  const server = await spawnVelvetServer(await freePort(), { SMTP_URL: `smtp://127.0.0.1:${sink.port}`, SMTP_FROM: "Velvet <velvet@example.test>" });
  try {
    await routeSync(page, server.url);
    await openApp(page, { paired: false });
    await page.getByRole("button", { name: "Create account" }).click();
    const email = newEmail();
    await page.getByRole("textbox", { name: "Email" }).fill(email);
    await page.getByLabel("Password", { exact: true }).fill(TEST_PASSWORD);
    await page.getByRole("button", { name: "Create account" }).click();
    await page.getByRole("checkbox", { name: "I've saved them" }).check();
    await page.getByRole("button", { name: "Continue" }).click();
    await expect(page.getByText("Confirm your email to start syncing. Your tasks are safe on this device.")).toBeVisible();
    await page.getByRole("button", { name: "Continue" }).click();
    await expect(board(page)).toBeVisible();

    await expect.poll(() => sink.messages.length, { timeout: 15_000 }).toBeGreaterThan(0);
    const hash = linkHash(messageText(sink.messages[0]), "verify");
    await openLink(page, hash);
    await expect(page.getByText("Your email is confirmed.")).toBeVisible();
    expect(new URL(page.url()).hash).toBe(""); // used: a reload won't send it again
    await page.getByRole("button", { name: "Continue" }).click();
    await expect(board(page)).toBeVisible();
    await expect.poll(async () => (await page.evaluate(() => window.__velvet!.call<SyncState>({ op: "sync" }))).status, { timeout: 15_000 }).toBe("idle");
  } finally {
    await server.stop();
    await sink.stop();
  }
});
