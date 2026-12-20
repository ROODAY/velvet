import type { Page } from "@playwright/test";
import { expect, openApp, test } from "./fixtures";

const cards = (page: Page) => page.getByTestId("card-title");
const sidebar = (page: Page) => page.getByRole("navigation", { name: "Sidebar" });

async function createList(page: Page, name: string) {
  await sidebar(page).getByRole("button", { name: "Create new list" }).click();
  await page.getByLabel("Enter name").fill(name);
  await page.getByRole("button", { name: "Done" }).click();
  // The dialog's close transition must finish before the next step, or it can still hold the click.
  await expect(page.getByRole("dialog", { name: "Create new list" })).toBeHidden();
}

const bodyBg = (page: Page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);

test("sidebar lists with counts", async ({ freshPage: page }) => {
  await openApp(page);
  await page.evaluate(() =>
    window.__velvet!.call({
      op: "exec",
      command: { AddTask: { list: "MyTasks", parent: null, title: "One", details: "", when: null, deadline: null, starred: false, repeat: null } },
    }),
  );
  await expect(sidebar(page).getByRole("link", { name: "All tasks" })).toBeVisible();
  await expect(sidebar(page).getByRole("link", { name: "Starred" })).toBeVisible();
  const row = sidebar(page).getByRole("listitem").first();
  await expect(row).toContainText("My Tasks");
  await expect(row.getByTestId("open-count")).toHaveText("1");
  await expect(row.getByRole("checkbox")).toBeChecked();
  await expect(cards(page)).toHaveText(["My Tasks"]);
  // The Lists chevron collapses the section.
  await sidebar(page).getByRole("button", { name: "Toggle collapsing lists" }).click();
  await expect(sidebar(page).getByRole("listitem")).toHaveCount(0);
});

test("create list adds a card", async ({ freshPage: page }) => {
  await openApp(page);
  await createList(page, "Groceries");
  await expect(page.getByText("List created")).toBeVisible();
  await expect(cards(page)).toHaveText(["My Tasks", "Groceries"]);
  await expect(sidebar(page).getByRole("checkbox", { name: "Groceries" })).toBeChecked();
});

test("unchecking a list hides its card and survives reload", async ({ freshPage: page }) => {
  await openApp(page);
  await createList(page, "Groceries");
  await expect(cards(page)).toHaveText(["My Tasks", "Groceries"]);
  // Clicking the row (not the checkbox itself) toggles too.
  await sidebar(page).getByRole("listitem").filter({ hasText: "Groceries" }).getByText("Groceries").click();
  await expect(cards(page)).toHaveText(["My Tasks"]);
  await page.reload();
  await expect(cards(page)).toHaveText(["My Tasks"]);
  await expect(sidebar(page).getByRole("checkbox", { name: "Groceries" })).not.toBeChecked();
  await sidebar(page).getByRole("checkbox", { name: "Groceries" }).check();
  await expect(cards(page)).toHaveText(["My Tasks", "Groceries"]);
});

test("duplicate list name shows inline error", async ({ freshPage: page }) => {
  await openApp(page);
  await createList(page, "Groceries");
  await expect(cards(page)).toHaveText(["My Tasks", "Groceries"]);
  await sidebar(page).getByRole("button", { name: "Create new list" }).click();
  await page.getByLabel("Enter name").fill("Groceries");
  await page.getByRole("button", { name: "Done" }).click();
  await expect(page.getByRole("dialog")).toContainText("A list with that name already exists");
  await expect(cards(page)).toHaveCount(2);
  await page.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("dialog")).toBeHidden();
});

test("create list dialog: Done is disabled while empty", async ({ freshPage: page }) => {
  await openApp(page);
  await sidebar(page).getByRole("button", { name: "Create new list" }).click();
  await expect(page.getByRole("button", { name: "Done" })).toBeDisabled();
});

test("starred route is served and shows the starred card", async ({ freshPage: page }) => {
  await openApp(page);
  await page.goto("/starred?test=1");
  await expect(cards(page)).toHaveText(["Starred"]);
  await expect(sidebar(page).getByRole("link", { name: "Starred" })).toHaveAttribute("aria-current", "page");
  await sidebar(page).getByRole("link", { name: "All tasks" }).click();
  await expect(page).toHaveURL(/\/\?test=1$/);
  await expect(cards(page)).toHaveText(["My Tasks"]);
});

test("theme follows system and can be forced", async ({ freshPage: page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await openApp(page);
  await expect.poll(() => bodyBg(page)).toBe("rgb(31, 31, 31)");
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(() => bodyBg(page)).toBe("rgb(250, 248, 253)");
  // Force dark while the system is light.
  await page.evaluate(() => localStorage.setItem("velvet.prefs", JSON.stringify({ theme: "dark" })));
  await page.reload();
  await expect.poll(() => bodyBg(page)).toBe("rgb(31, 31, 31)");
  await page.evaluate(() => localStorage.setItem("velvet.prefs", JSON.stringify({ theme: "light" })));
  await page.emulateMedia({ colorScheme: "dark" });
  await page.reload();
  await expect.poll(() => bodyBg(page)).toBe("rgb(250, 248, 253)");
});

test("scrollbars are thin, a rounded thumb in the divider colour, as in Google Tasks", async ({ freshPage: page, browserName }) => {
  // Headless browsers draw no scrollbars at all, so this reads the style the page gives them, in both themes.
  const scrollbar = () =>
    page.getByRole("navigation", { name: "Sidebar" }).evaluate((nav) => {
      const bar = getComputedStyle(nav, "::-webkit-scrollbar");
      const thumb = getComputedStyle(nav, "::-webkit-scrollbar-thumb");
      return { width: bar.width, thumb: thumb.backgroundColor, radius: thumb.borderTopLeftRadius, stdColor: getComputedStyle(nav).scrollbarColor };
    });
  for (const [scheme, divider] of [["light", "rgb(196, 199, 197)"], ["dark", "rgb(68, 71, 70)"]] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await openApp(page);
    const s = await scrollbar();
    // Firefox has no `::-webkit-scrollbar`; it gets the standard properties instead. Playwright's Firefox forces
    // `scrollbar-width: none` over the page's (it reads "none" with or without ours), so only the colour shows here.
    if (browserName === "firefox") expect(s.stdColor).toBe(`${divider} rgba(0, 0, 0, 0)`);
    else expect([s.width, s.thumb, s.radius]).toEqual(["8px", divider, "4px"]);
  }
});

test("menu button collapses sidebar", async ({ freshPage: page }) => {
  await openApp(page);
  await expect(sidebar(page)).toBeVisible();
  await page.getByRole("button", { name: "Main menu" }).click();
  await expect(sidebar(page)).toHaveCount(0);
  await page.reload();
  await expect(sidebar(page)).toHaveCount(0);
  await page.getByRole("button", { name: "Main menu" }).click();
  await expect(sidebar(page)).toBeVisible();
});

test("visual parity: card width, top bar, buttons, hidden drag handle", async ({ freshPage: page }) => {
  await page.setViewportSize({ width: 2560, height: 1200 });
  await openApp(page);
  const card = page.getByTestId("list-card").first();
  const box = (await card.boundingBox())!;
  expect(Math.abs(box.width - 680)).toBeLessThan(2);
  expect((await page.locator("header").boundingBox())!.height).toBe(64);
  expect((await sidebar(page).boundingBox())!.width).toBe(256);
  const create = sidebar(page).getByRole("button", { name: "Create", exact: true });
  const cb = (await create.boundingBox())!;
  expect([Math.round(cb.width), Math.round(cb.height)]).toEqual([116, 56]);
  await expect(page.getByTestId("card-handle").first()).toHaveCSS("opacity", "0");
  await create.click();
  await expect(page.getByRole("button", { name: "Save" })).toHaveCSS("text-transform", "none");
  const paper = page.getByRole("dialog").locator("xpath=ancestor-or-self::*[contains(@class,'MuiDialog-paper')]").first();
  expect(Math.abs((await paper.boundingBox())!.width - 540)).toBeLessThan(2);
});

// Google's board: cards stay side by side in one row, sharing the width between 300 and 680 px, and the board
// scrolls sideways once they reach 300.
test("cards shrink side by side at the default laptop size", async ({ freshPage: page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openApp(page);
  await page.evaluate(() => window.__velvet!.call({ op: "exec", command: { CreateList: { name: "Errands" } } }));
  const cards = page.getByTestId("list-card");
  await expect(cards).toHaveCount(2);
  const first = (await cards.nth(0).boundingBox())!;
  const second = (await cards.nth(1).boundingBox())!;
  expect(second.y).toBe(first.y);
  expect(second.x).toBeGreaterThan(first.x + first.width);
  expect(Math.abs(first.width - second.width)).toBeLessThan(1);
  expect(first.width).toBeGreaterThan(300);
  expect(first.width).toBeLessThan(680);
  const board = await page.getByRole("main").evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
  expect(board.scroll).toBeLessThanOrEqual(board.client);
});

test("cards stop at 300 px and the board scrolls sideways in a narrow window", async ({ freshPage: page }) => {
  await page.setViewportSize({ width: 800, height: 800 });
  await openApp(page);
  await page.evaluate(() => window.__velvet!.call({ op: "exec", command: { CreateList: { name: "Errands" } } }));
  const cards = page.getByTestId("list-card");
  await expect(cards).toHaveCount(2);
  const first = (await cards.nth(0).boundingBox())!;
  const second = (await cards.nth(1).boundingBox())!;
  expect(Math.round(first.width)).toBe(300);
  expect(Math.round(second.width)).toBe(300);
  expect(second.y).toBe(first.y);
  const main = page.getByRole("main");
  const board = await main.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
  expect(board.scroll).toBeGreaterThan(board.client);
  // Scrolled fully to the right, the second card is in view and the first card's left edge is not cut off at the start.
  await main.evaluate((el) => el.scrollTo({ left: 0 }));
  expect((await cards.nth(0).boundingBox())!.x).toBeGreaterThanOrEqual((await main.boundingBox())!.x);
  await main.evaluate((el) => el.scrollTo({ left: el.scrollWidth }));
  const after = (await cards.nth(1).boundingBox())!;
  expect(after.x + after.width).toBeLessThanOrEqual(800);
});

test("back and forward move between My Tasks and Starred", async ({ freshPage: page }) => {
  await openApp(page);
  await expect(cards(page)).toHaveText(["My Tasks"]);
  await sidebar(page).getByRole("link", { name: "Starred" }).click();
  await expect(cards(page)).toHaveText(["Starred"]);
  await expect(page).toHaveURL(/\/starred/);
  await page.goBack();
  await expect(cards(page)).toHaveText(["My Tasks"]);
  await expect(sidebar(page).getByRole("link", { name: "All tasks" })).toHaveAttribute("aria-current", "page");
  await page.goForward();
  await expect(cards(page)).toHaveText(["Starred"]);
  await expect(sidebar(page).getByRole("link", { name: "Starred" })).toHaveAttribute("aria-current", "page");
  await page.goBack();
  await expect(cards(page)).toHaveText(["My Tasks"]);
});
