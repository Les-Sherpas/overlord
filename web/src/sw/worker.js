/**
 * Overlord's service worker: the app shell, and nothing else. `vite-plugin-pwa.ts` fills in the two placeholders for
 * each production build; the dev server never registers it.
 *
 * - `/api/*`, `/lavish/*`, `/plugins/v/*` (artifact and plugin frames, whose loads are navigations),
 *   `/lens-frame.html` (a lens frame's shell), `/healthz`, the worker itself and every
 *   path it does not know go to the network untouched: no read, no event stream, no auth answer is ever cached.
 * - A page load asks the network first, so a running Mac always serves the shell it has now; only when the Mac
 *   cannot be reached (or takes longer than `NAVIGATION_TIMEOUT_MS`) does this build's cached `index.html` answer.
 * - The shell's files (this build's precache list, and any hashed `/assets/` file) are served from the cache.
 * - `/sw-reset` unregisters the worker and drops its caches: the kill switch.
 *
 * A new build installs, takes over at once and tells every page its version; a page drawn by another build offers a
 * reload. The cache of the build before stays one more version, so a page still open on it keeps its lazy chunks.
 */
const VERSION = "__VERSION__";
const PREFIX = "__CACHE_PREFIX__";
const ACTIVATED = "__ACTIVATED__";
const CACHE = `${PREFIX}${VERSION}`;
const PRECACHE = new Set(__PRECACHE__);
const NAVIGATION_TIMEOUT_MS = 4000;

/** What the worker does with a GET on its own origin: leave it to the network, or answer it itself. */
function policy(pathname, mode) {
  if (pathname === "/sw-reset") {
    return "reset";
  }
  if (
    pathname === "/api" ||
    pathname.startsWith("/api/") ||
    pathname.startsWith("/lavish/") ||
    pathname.startsWith("/plugins/v/") ||
    pathname === "/lens-frame.html" ||
    pathname === "/healthz" ||
    pathname === "/sw.js"
  ) {
    return "network";
  }
  if (mode === "navigate") {
    return "shell";
  }
  if (PRECACHE.has(pathname) || pathname.startsWith("/assets/")) {
    return "cache";
  }
  return "network";
}

self.addEventListener("install", (event) => {
  event.waitUntil(
    caches
      .open(CACHE)
      .then((cache) =>
        cache.addAll(
          [...PRECACHE].map(
            (path) => new Request(new URL(path, self.location.origin), { cache: "reload" }),
          ),
        ),
      )
      .then(() => self.skipWaiting()),
  );
});

/** Every shell cache but this build's and the one just before it (the keys come in creation order). */
async function staleCaches() {
  const shells = (await caches.keys()).filter((key) => key.startsWith(PREFIX) && key !== CACHE);
  return shells.slice(0, -1);
}

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      await Promise.all((await staleCaches()).map((key) => caches.delete(key)));
      await self.clients.claim();
      const pages = await self.clients.matchAll({ type: "window" });
      for (const page of pages) {
        page.postMessage({ type: ACTIVATED, version: VERSION });
      }
    })(),
  );
});

/** The network's page, or this build's shell once the network failed or kept the page waiting too long. */
async function shell(request) {
  const network = fetch(request);
  const late = new Promise((resolve) => {
    setTimeout(() => resolve(null), NAVIGATION_TIMEOUT_MS);
  });
  const first = await Promise.race([network.catch(() => null), late]);
  if (first !== null) {
    return first;
  }
  const cached = await caches
    .open(CACHE)
    .then((cache) => cache.match("/index.html"))
    .catch(() => undefined);
  return cached ?? network;
}

/**
 * A shell file from this build's cache, else a hashed asset from the build before (a page still on it), else the
 * network, kept when it is the file itself: the SPA's `index.html` answering a missing asset is never stored.
 */
async function cached(request, pathname) {
  // Runtime storage is optional; when it is unavailable the request still goes to the network.
  const cache = await caches.open(CACHE).catch(() => undefined);
  const own = await cache?.match(request).catch(() => undefined);
  if (own !== undefined) {
    return own;
  }
  if (pathname.startsWith("/assets/")) {
    const older = await caches.match(request).catch(() => undefined);
    if (older !== undefined) {
      return older;
    }
  }
  const response = await fetch(request);
  const html = (response.headers.get("content-type") ?? "").startsWith("text/html");
  if (cache !== undefined && response.ok && response.type === "basic" && !html) {
    await cache.put(request, response.clone()).catch(() => undefined);
  }
  return response;
}

/** The kill switch: attempt all cleanup even if one operation fails, then load the network page. */
async function reset(request) {
  await Promise.allSettled([
    self.registration.unregister(),
    caches
      .keys()
      .then((keys) =>
        Promise.allSettled(
          keys.filter((key) => key.startsWith(PREFIX)).map((key) => caches.delete(key)),
        ),
      ),
  ]);
  return fetch(request);
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") {
    return;
  }
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) {
    return;
  }
  const action = policy(url.pathname, request.mode);
  if (action === "shell") {
    event.respondWith(shell(request));
  } else if (action === "cache") {
    event.respondWith(cached(request, url.pathname));
  } else if (action === "reset") {
    event.respondWith(reset(request));
  }
});
