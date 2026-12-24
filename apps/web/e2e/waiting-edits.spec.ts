// Edits made while a sync waits for the network: they wait too, and closing the page must not lose them.
import { expect, openApp, readSetting, routeSync, test } from "./fixtures";

test("a task added during a sync is there after closing the page, once", async ({ freshPage: page, syncServer }) => {
  await routeSync(page, syncServer);
  await openApp(page);
  await page.evaluate(() => window.__velvet!.call({ op: "sync" }));

  // Every sync request from here on stays unanswered.
  let held = 0;
  await page.route("**/sync/**", () => void held++);
  await page.evaluate(() => void window.__velvet!.call({ op: "sync" }).catch(() => undefined));
  await expect.poll(() => held).toBeGreaterThan(0);

  await page.getByRole("button", { name: "Add a task" }).first().click();
  await page.keyboard.type("Keep me");
  await page.keyboard.press("Enter");
  await expect.poll(() => readSetting(page, "waitingEdits")).toHaveLength(1);

  await page.goto("about:blank");
  await openApp(page);
  await expect(page.getByText("Keep me", { exact: true })).toHaveCount(1);
  await expect.poll(() => readSetting(page, "waitingEdits")).toBeUndefined();
});
