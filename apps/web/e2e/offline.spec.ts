// The app opens while the server can't be reached (src/offline/sw.js), each test on a server of its own (deploys.ts)
// that forbids the browser's own cache.
import type { Page } from "@playwright/test";
import { type Deploys, test } from "./deploys";
import { cliJoin, expect, openApp } from "./fixtures";

test.use({ serviceWorkers: "allow" });

const row = (page: Page, title: string) => page.getByTestId("task-row").filter({ hasText: title });
const title = (page: Page) => page.getByPlaceholder("Title");

async function addTask(page: Page, text: string) {
  await page.getByRole("button", { name: "Add a task" }).first().click();
  await title(page).fill(text);
  await page.keyboard.press("Enter");
  await expect(row(page, text)).toBeVisible();
  await page.keyboard.press("Escape");
}

/** The build of a page's HTML, as deploys.ts names them. */
const buildIn = (html: string) => /\/assets\/index-[\w-]{8}(?:-([bc]))?\.js/.exec(html)?.[1] ?? "a";
const running = async (page: Page) => buildIn(await page.content());

/** The complete builds in the browser, oldest first. */
const storedBuilds = async (page: Page) =>
  (
    await page.evaluate(async () => {
      const found: { order: number; html: string }[] = [];
      for (const cacheName of await caches.keys()) {
        const [html, order] = await Promise.all(["/", "/order"].map(async (p) => (await caches.match(p, { cacheName }))?.text()));
        if (html !== undefined) found.push({ order: Number(order), html });
      }
      return found.sort((a, b) => a.order - b.order).map((f) => f.html);
    })
  ).map(buildIn);

/** Waits until the browser has `builds`, and a service worker to open them. */
const waitStored = async (page: Page, builds: string[]) => {
  await expect.poll(() => storedBuilds(page), { timeout: 30_000 }).toEqual(builds);
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => undefined));
  await expect.poll(() => page.evaluate(async () => (await navigator.serviceWorker.getRegistration())?.active?.state)).toBe("activated");
};

test("without the server the app opens, and what is changed then syncs later", async ({ context, deploys, cli }) => {
  const page = await context.newPage();
  await openApp(page);
  await cliJoin(page, cli);
  await addTask(page, "Before");
  await waitStored(page, ["a"]);

  deploys.mode = "down";
  const answer = await page.reload();
  expect(answer!.headers()["content-security-policy"]).toContain("default-src 'self'");
  await expect(row(page, "Before")).toBeVisible();
  await addTask(page, "Added offline");
  await row(page, "Before").click();
  await title(page).fill("Edited offline");
  await page.keyboard.press("Enter");
  await expect(row(page, "Edited offline")).toBeVisible();
  // Every page of the app opens, also in a new tab, with the tasks changed meanwhile.
  await page.close();
  const next = await context.newPage();
  await next.goto("/list/My%20Tasks?test=1");
  await expect(row(next, "Added offline")).toBeVisible();
  await expect(row(next, "Edited offline")).toBeVisible();

  deploys.mode = "up";
  await expect.poll(() => next.evaluate(async () => (await window.__velvet!.call<{ status: string }>({ op: "sync" })).status)).toBe("idle");
  await cli(["sync"]);
  const list = await cli(["--json", "show"]);
  expect(list).toContain("Added offline");
  expect(list).toContain("Edited offline");
});

test("a new version arrives with one reload, and is then the one that opens offline", async ({ context, deploys }) => {
  const page = await context.newPage();
  await openApp(page);
  await waitStored(page, ["a"]);
  for (const [build, stored] of [
    ["b", ["a", "b"]],
    ["c", ["b", "c"]],
    ["b", ["c", "b"]], // the server went back
  ] as const) {
    deploys.build = build;
    deploys.mode = "up";
    await openApp(page);
    expect(await running(page)).toBe(build);
    await waitStored(page, [...stored]);
    deploys.mode = "down";
    await openApp(page);
    expect(await running(page)).toBe(build);
  }
});

for (const [what, then] of [
  ["a deploy", (d: Deploys) => void (d.build = "c")],
  ["a login page", (d: Deploys) => void (d.mode = "login")],
] as const) {
  test(`${what} while a version is being stored: nothing of it counts`, async ({ context, deploys }) => {
    const page = await context.newPage();
    await openApp(page);
    await waitStored(page, ["a"]);
    // It comes when b's service worker asks for its second file.
    deploys.build = "b";
    let storing = false;
    let files = 0;
    deploys.onRequest = (pathname) => {
      if (pathname === "/sw.js") storing = true;
      else if (storing && pathname.startsWith("/assets/") && ++files === 2) then(deploys);
    };
    await openApp(page);
    expect(await running(page)).toBe("b");
    await expect.poll(() => files).toBeGreaterThanOrEqual(2);
    await expect.poll(() => page.evaluate(async () => (await caches.keys()).length)).toBe(1);
    expect(await storedBuilds(page)).toEqual(["a"]);
    deploys.mode = "down";
    await openApp(page);
    expect(await running(page)).toBe("a");
    deploys.build = "c";
    deploys.mode = "up";
    await openApp(page);
    await waitStored(page, ["a", "c"]);
  });
}

test("the page of another version than the service worker's isn't stored", async ({ context, deploys }) => {
  // Only the page that the service worker gets is another version's.
  let storing = false;
  let asked = 0;
  deploys.onRequest = (pathname) => {
    if (pathname === "/sw.js") storing = true;
    if (storing && pathname === "/") asked++;
    deploys.build = storing && pathname === "/" ? "b" : "a";
  };
  const page = await context.newPage();
  await openApp(page);
  await expect.poll(() => asked).toBeGreaterThan(0);
  await page.waitForTimeout(3000);
  expect(await storedBuilds(page)).toEqual([]);
});

test("a version stored only in part is not opened", async ({ context, deploys }) => {
  const page = await context.newPage();
  await openApp(page);
  await waitStored(page, ["a"]);
  // As a browser leaves it that stops while it stores.
  await page.evaluate(async () => (await caches.open("velvet-app-half")).put("/order", new Response("9")));
  deploys.mode = "down";
  await openApp(page);
  expect(await running(page)).toBe("a");
});

for (const mode of ["502", "404", "slow"] as const) {
  test(`the stored app opens when the server's answer is ${mode}`, async ({ context, deploys }) => {
    const page = await context.newPage();
    await openApp(page);
    await waitStored(page, ["a"]);
    deploys.mode = mode;
    await openApp(page);
  });
}

for (const [mode, text] of [
  ["redirect", "Elsewhere"],
  ["401", "Answer 401"],
] as const) {
  test(`an answer ${mode} goes through`, async ({ context, deploys }) => {
    const page = await context.newPage();
    await openApp(page);
    await waitStored(page, ["a"]);
    deploys.mode = mode;
    await page.goto("/");
    await expect(page.getByText(text)).toBeVisible();
  });
}

test.describe("a password prompt in front of the server", () => {
  test.use({ httpCredentials: { username: "u", password: "p" } });

  test("still comes up, and the app opens after it", async ({ context, deploys }) => {
    const page = await context.newPage();
    await openApp(page);
    await waitStored(page, ["a"]);
    deploys.mode = "password";
    await openApp(page);
    await waitStored(page, ["a"]);
    deploys.mode = "down";
    await openApp(page);
  });
});

test("only the app's own addresses open offline", async ({ context, deploys }) => {
  const page = await context.newPage();
  await openApp(page);
  await waitStored(page, ["a"]);
  deploys.mode = "502";
  for (const path of ["/licenses-npm.txt", "/healthz", "/missing"]) {
    await page.goto(path);
    await expect(page.getByText("Answer 502")).toBeVisible();
  }
  await page.goto("/agenda?test=1");
  await expect(page.getByRole("navigation", { name: "Sidebar" })).toBeVisible();
  deploys.mode = "down";
  await expect(page.goto("/sync/")).rejects.toThrow();
});

test("nothing of an address is stored", async ({ context }) => {
  const page = await context.newPage();
  await openApp(page);
  await waitStored(page, ["a"]);
  await page.goto("/search?q=SECRET1&test=1#/reset?token=SECRET2");
  await page.reload();
  const kept = await page.evaluate(async () => {
    const out: string[] = [];
    for (const name of await caches.keys()) {
      const cache = await caches.open(name);
      for (const r of await cache.keys()) out.push(r.url, JSON.stringify([...r.headers]), r.referrer);
      out.push(await (await cache.match("/"))!.text());
    }
    return out.join("\n");
  });
  expect(kept).toContain("/assets/index-");
  expect(kept).not.toContain("SECRET");
});

test("with too little storage the app works as without it", async ({ context, deploys, browserName }) => {
  test.skip(browserName !== "chromium", "only Chromium can be given less storage");
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  await cdp.send("Storage.overrideQuotaForOrigin", { origin: deploys.url, quotaSize: 3_000_000 });
  let asked = 0;
  deploys.onRequest = (pathname) => void (pathname.endsWith(".wasm") && asked++);
  await openApp(page);
  await expect.poll(() => asked).toBe(2); // the engine's, and the service worker's to store
  await expect.poll(() => page.evaluate(async () => (await navigator.serviceWorker.getRegistration()) === undefined && (await caches.keys()).length)).toBe(0);
  await addTask(page, "Still works");
});
