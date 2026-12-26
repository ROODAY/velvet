// The service worker: it keeps the app's own files in the browser, so that Velvet opens while the server can't be
// reached. The build (vite.config.ts) fills in the first two lines and writes it to /sw.js; main.tsx registers it.
const BUILD = "__BUILD__";
const FILES = ["__FILES__"];

/** Each build has a cache of its own: its files, `ORDER`, and last the page, so one with a page is complete. */
const PREFIX = "velvet-app-";
const NAME = PREFIX + BUILD;
const PAGE = "/";
/** Not a file: a number, highest in the build stored last. */
const ORDER = "/order";
/** A server that takes longer for a page counts as out of reach. */
const WAIT_MS = 4000;
/** The app's own addresses (src/app/route.ts). */
const PAGES = /^\/(starred|agenda|search|list|list\/.*)?$/;

const stored = (path, cacheName) => caches.match(path, { cacheName, ignoreVary: true });

/** The build stored last, of those that are complete: its cache's name, `order` and page; null when there is none. */
async function newest() {
  let last = null;
  for (const name of await caches.keys()) {
    if (!name.startsWith(PREFIX)) continue;
    const [page, n] = await Promise.all([stored(PAGE, name), stored(ORDER, name)]);
    const order = Number(await n?.text());
    if (page && order > (last?.order ?? 0)) last = { name, order, page };
  }
  return last;
}

/** Fetches one of this build's files. A server or a login page may answer something else in its place. */
async function get(path) {
  const res = await fetch(path, path === PAGE ? { cache: "no-store" } : {});
  const isPage = (res.headers.get("Content-Type") ?? "").startsWith("text/html");
  if (!res.ok || res.redirected || isPage !== (path === PAGE)) throw new Error(`${path}: ${res.status}`);
  return res;
}

/** Stores this build, all of it or nothing. A failed try is made again at a later page load. */
async function install() {
  const last = await newest();
  // The build before stays, for a tab that still runs it.
  for (const name of await caches.keys()) if (name.startsWith(PREFIX) && name !== NAME && name !== last?.name) await caches.delete(name);
  try {
    const page = await get(PAGE);
    // After a deploy the page is another build's.
    const names = [...(await page.clone().text()).matchAll(/"(\/assets\/[^"]+)"/g)].map((m) => m[1]);
    if (names.length === 0 || !names.every((n) => FILES.includes(n))) throw new Error("the page isn't this build's");
    const cache = await caches.open(NAME);
    for (const f of FILES) if (!(await stored(f, NAME))) await cache.put(f, await get(f));
    await cache.put(ORDER, new Response(String((last?.order ?? 0) + 1)));
    await cache.put(PAGE, page);
  } catch (e) {
    if (last?.name !== NAME) await caches.delete(NAME); // it may have filled the storage the tasks need
    throw e;
  }
}

/**
 * For a password prompt in front of the server (Basic auth): a browser may not show it for a service worker's request. So
 * this one goes, and the page loads again without it. That page registers it again; the stored files stay.
 */
async function askPassword(answer) {
  if (!(await self.registration.unregister())) return answer;
  return new Response("<script>location.reload()</script>", { headers: { "Content-Type": "text/html" } });
}

/** The server's page, so that a new version arrives with a reload. The stored one only when the server is down or slow. */
async function openPage(request) {
  const answer = fetch(request);
  const good = answer.then(
    (r) => (r.status === 404 || r.status >= 500 ? null : r.headers.has("WWW-Authenticate") ? askPassword(r) : r), // a redirect or a login page goes through
    () => null,
  );
  const late = new Promise((resolve) => setTimeout(() => resolve(null), WAIT_MS));
  return (await Promise.race([good, late])) ?? (await newest().catch(() => null))?.page ?? answer;
}

self.addEventListener("install", (e) => {
  self.skipWaiting(); // what is below doesn't depend on the build
  e.waitUntil(install());
});

self.addEventListener("fetch", (e) => {
  const { pathname, origin } = new URL(e.request.url);
  if (e.request.method !== "GET" || origin !== location.origin) return;
  if (e.request.mode === "navigate") {
    if (PAGES.test(pathname)) e.respondWith(openPage(e.request));
  } else if (pathname.startsWith("/assets/")) {
    // Its name changes with its contents, so whichever build stored it, it is right.
    e.respondWith(
      stored(pathname)
        .catch(() => undefined)
        .then((r) => r ?? fetch(e.request)),
    );
  }
});
