/**
 * The service worker's cache policy, run as the browser would run it: the built `sw.js` (the template with a version
 * and precache list in place) evaluated against a fake worker scope, a fake Cache Storage and a fake network.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CACHE_PREFIX, renderWorker, SW_ACTIVATED } from "./render";
import template from "./worker.js?raw";

const ORIGIN = "https://overlord.example";
const PRECACHE = [
  "/assets/index-a1.js",
  "/assets/index-b2.css",
  "/index.html",
  "/manifest.webmanifest",
];

type Listener = (event: never) => void;

/** A Cache Storage in memory: caches by name in creation order, each a map from path to response. */
class FakeCaches {
  readonly stores = new Map<string, Map<string, Response>>();

  private store(name: string): Map<string, Response> {
    let store = this.stores.get(name);
    if (store === undefined) {
      store = new Map();
      this.stores.set(name, store);
    }
    return store;
  }

  open(name: string) {
    const store = this.store(name);
    return Promise.resolve({
      addAll: async (requests: readonly Request[]) => {
        for (const request of requests) {
          store.set(new URL(request.url, ORIGIN).pathname, await network(request));
        }
      },
      match: (request: Request | string) => Promise.resolve(store.get(pathOf(request))?.clone()),
      put: (request: Request, response: Response) => {
        store.set(pathOf(request), response);
        return Promise.resolve();
      },
    });
  }

  keys() {
    return Promise.resolve([...this.stores.keys()]);
  }

  delete(name: string) {
    return Promise.resolve(this.stores.delete(name));
  }

  match(request: Request) {
    for (const store of this.stores.values()) {
      const found = store.get(pathOf(request));
      if (found !== undefined) {
        return Promise.resolve(found.clone());
      }
    }
    return Promise.resolve(undefined);
  }
}

function pathOf(request: Request | string): string {
  return new URL(typeof request === "string" ? request : request.url, ORIGIN).pathname;
}

/** What the fake network answers: the path's body, a failure while `down`, or nothing ever while `hang`. */
let down = false;
let hang = false;
let fetched: string[] = [];
function network(request: Request): Promise<Response> {
  const path = pathOf(request);
  fetched.push(path);
  if (hang) {
    return new Promise(() => undefined);
  }
  if (down) {
    return Promise.reject(new TypeError("Failed to fetch"));
  }
  const html = path === "/index.html" || !path.includes(".");
  const answer = new Response(html ? "<html>network</html>" : `network ${path}`, {
    headers: { "content-type": html ? "text/html;charset=utf-8" : "text/javascript" },
  });
  // A browser's same-origin answer; a constructed Response says "default".
  Object.defineProperty(answer, "type", { value: "basic" });
  return Promise.resolve(answer);
}

/** One worker, evaluated fresh: its listeners, its caches and what it told the pages. */
function boot(version = "abc123", caches = new FakeCaches()) {
  const listeners = new Map<string, Listener>();
  const posted: unknown[] = [];
  const scope = {
    addEventListener: (type: string, listener: Listener) => listeners.set(type, listener),
    clients: {
      claim: vi.fn(() => Promise.resolve()),
      matchAll: () => Promise.resolve([{ postMessage: (data: unknown) => posted.push(data) }]),
    },
    location: new URL(`${ORIGIN}/sw.js`),
    registration: { unregister: vi.fn(() => Promise.resolve(true)) },
    skipWaiting: vi.fn(() => Promise.resolve()),
  };
  const source = renderWorker(template, { precache: PRECACHE, version });
  new Function("self", "caches", "fetch", source)(scope, caches, network);
  /** Run a lifecycle event and wait for what it asked to wait for. */
  const lifecycle = async (type: "activate" | "install") => {
    let work: Promise<unknown> = Promise.resolve();
    listeners.get(type)?.({ waitUntil: (p: Promise<unknown>) => (work = p) } as never);
    await work;
  };
  /** A fetch event: the worker's answer, or `null` when it left the request to the network. */
  const request = async (
    path: string,
    init: { method?: string; mode?: RequestMode } = {},
  ): Promise<Response | null> => {
    const url = path.startsWith("http") ? path : `${ORIGIN}${path}`;
    const req = new Request(url, { method: init.method ?? "GET" });
    Object.defineProperty(req, "mode", { value: init.mode ?? "cors" });
    // An array, since TS does not see the assignment inside the worker's callback.
    const answers: Promise<Response>[] = [];
    listeners.get("fetch")?.({
      request: req,
      respondWith: (r: Promise<Response>) => answers.push(r),
    } as never);
    const [answer] = answers;
    return answer === undefined ? null : await answer;
  };
  return { caches, lifecycle, posted, request, scope };
}

beforeEach(() => {
  down = false;
  hang = false;
  fetched = [];
});

afterEach(() => {
  vi.useRealTimers();
});

describe("the service worker", () => {
  it("precaches this build's shell on install and takes over at once", async () => {
    const worker = boot();
    await worker.lifecycle("install");
    expect([...(worker.caches.stores.get(`${CACHE_PREFIX}abc123`)?.keys() ?? [])].sort()).toEqual(
      PRECACHE,
    );
    expect(worker.scope.skipWaiting).toHaveBeenCalledOnce();
  });

  it.each([
    "/api/snapshot?project=%2Fp",
    "/api/auth/me",
    "/api/auth/login",
    "/api/sessions/a1/events",
    "/api/stream?project=%2Fp",
    "/api",
    "/healthz",
    "/sw.js",
    "/lavish/v/c4p/artifact/k3y/index.html?artifact_load_token=t&artifact_revision=2",
    "/lavish/v/c4p/artifact/k3y/img/chart.png",
    "/lavish/v/c4p/sdk.js?key=k3y",
    "/lavish/v/c4p/_overlord/theme.css",
    "/plugins/v/test-plugin/1.2.3/index.html",
    "/lens-frame.html",
  ])("leaves %s to the network, untouched and uncached", async (path) => {
    const worker = boot();
    await worker.lifecycle("install");
    expect(await worker.request(path)).toBeNull();
    expect(await worker.request(path, { mode: "navigate" })).toBeNull();
  });

  it("leaves a file outside the shell (the cats' atlas) to the network", async () => {
    const worker = boot();
    await worker.lifecycle("install");
    expect(await worker.request("/cats/atlas.json")).toBeNull();
  });

  it("leaves every write and every other origin to the network", async () => {
    const worker = boot();
    expect(await worker.request("/assets/index-a1.js", { method: "POST" })).toBeNull();
    expect(await worker.request("https://elsewhere.example/assets/index-a1.js")).toBeNull();
  });

  it("serves a page from the network while the Mac answers, and the cached shell once it doesn't", async () => {
    const worker = boot();
    await worker.lifecycle("install");
    expect(await (await worker.request("/inbox", { mode: "navigate" }))?.text()).toBe(
      "<html>network</html>",
    );
    down = true;
    const offline = await worker.request("/inbox", { mode: "navigate" });
    expect(offline?.status).toBe(200);
    expect(
      await worker.caches.stores.get(`${CACHE_PREFIX}abc123`)?.get("/index.html")?.text(),
    ).toBe("<html>network</html>");
    expect(await offline?.text()).toBe("<html>network</html>");
  });

  it("answers a page with the cached shell when the network hangs past its timeout", async () => {
    const worker = boot();
    await worker.lifecycle("install");
    vi.useFakeTimers();
    hang = true;
    const pending = worker.request("/inbox", { mode: "navigate" });
    await vi.advanceTimersByTimeAsync(4000);
    expect(await (await pending)?.text()).toBe("<html>network</html>");
  });

  it("serves the shell's files from the cache, and keeps a lazy chunk once fetched", async () => {
    const worker = boot();
    await worker.lifecycle("install");
    fetched = [];
    expect(await (await worker.request("/assets/index-a1.js"))?.text()).toBe(
      "network /assets/index-a1.js",
    );
    expect(fetched).toEqual([]);
    await worker.request("/assets/page-c3.js");
    expect(worker.caches.stores.get(`${CACHE_PREFIX}abc123`)?.has("/assets/page-c3.js")).toBe(true);
  });

  it("serves a fetched asset when runtime cache persistence is refused", async () => {
    const worker = boot();
    const cache = await worker.caches.open(`${CACHE_PREFIX}abc123`);
    vi.spyOn(cache, "put").mockRejectedValue(new DOMException("Cache full", "QuotaExceededError"));
    vi.spyOn(worker.caches, "open").mockResolvedValue(cache);

    const path = "/assets/page-c3.js";
    expect(await (await worker.request(path))?.text()).toBe(`network ${path}`);
    expect(await cache.match(path)).toBeUndefined();
  });

  it("fetches a shell asset when cache storage cannot be opened", async () => {
    const worker = boot();
    vi.spyOn(worker.caches, "open").mockRejectedValue(
      new DOMException("Unavailable", "InvalidStateError"),
    );

    const path = "/assets/index-a1.js";
    expect(await (await worker.request(path))?.text()).toBe(`network ${path}`);
  });

  it("never keeps the SPA's index.html answering for a missing asset", async () => {
    const worker = boot();
    await worker.request("/assets/gone");
    expect(worker.caches.stores.get(`${CACHE_PREFIX}abc123`)?.has("/assets/gone")).toBe(false);
  });

  it("on activation keeps its own cache and the one before, drops older ones, and tells the pages its build", async () => {
    const caches = new FakeCaches();
    for (const name of [`${CACHE_PREFIX}a1a1`, `${CACHE_PREFIX}b2b2`, "someone-else"]) {
      await caches.open(name);
    }
    const worker = boot("c3c3", caches);
    await worker.lifecycle("install");
    await worker.lifecycle("activate");
    expect([...caches.stores.keys()]).toEqual([
      `${CACHE_PREFIX}b2b2`,
      "someone-else",
      `${CACHE_PREFIX}c3c3`,
    ]);
    expect(worker.scope.clients.claim).toHaveBeenCalledOnce();
    expect(worker.posted).toEqual([{ type: SW_ACTIVATED, version: "c3c3" }]);
  });

  it("serves a page still on the previous build its hashed chunk from that build's cache", async () => {
    const caches = new FakeCaches();
    await (await caches.open(`${CACHE_PREFIX}a1a1`)).put(
      new Request(`${ORIGIN}/assets/old-page.js`),
      new Response("old chunk"),
    );
    const worker = boot("c3c3", caches);
    await worker.lifecycle("install");
    await worker.lifecycle("activate");
    down = true;
    expect(await (await worker.request("/assets/old-page.js"))?.text()).toBe("old chunk");
  });

  it("loads /sw-reset and removes accessible shell caches even if another cannot be deleted", async () => {
    const worker = boot();
    const blocked = `${CACHE_PREFIX}blocked`;
    const removable = `${CACHE_PREFIX}removable`;
    await worker.caches.open(blocked);
    await worker.caches.open(removable);
    await worker.caches.open("someone-else");
    const remove = worker.caches.delete.bind(worker.caches);
    vi.spyOn(worker.caches, "delete").mockImplementation((name) =>
      name === blocked ? Promise.reject(new Error("Cache deletion refused")) : remove(name),
    );

    const page = await worker.request("/sw-reset", { mode: "navigate" });
    expect(await page?.text()).toBe("<html>network</html>");
    expect(worker.scope.registration.unregister).toHaveBeenCalledOnce();
    expect([...worker.caches.stores.keys()]).toEqual([blocked, "someone-else"]);
  });

  it("loads /sw-reset even if shell caches cannot be listed", async () => {
    const worker = boot();
    vi.spyOn(worker.caches, "keys").mockRejectedValue(new Error("Cache listing refused"));

    const page = await worker.request("/sw-reset", { mode: "navigate" });
    expect(await page?.text()).toBe("<html>network</html>");
    expect(worker.scope.registration.unregister).toHaveBeenCalledOnce();
  });

  it("loads /sw-reset and removes shell caches even if unregistration fails", async () => {
    const worker = boot();
    await worker.caches.open(`${CACHE_PREFIX}abc123`);
    worker.scope.registration.unregister.mockRejectedValue(new Error("Unregistration refused"));

    const page = await worker.request("/sw-reset", { mode: "navigate" });
    expect(await page?.text()).toBe("<html>network</html>");
    expect([...worker.caches.stores.keys()]).toEqual([]);
  });

  it("at /sw-reset unregisters itself and drops every shell cache before loading the page", async () => {
    const worker = boot();
    await worker.lifecycle("install");
    await worker.caches.open("someone-else");
    const page = await worker.request("/sw-reset", { mode: "navigate" });
    expect(worker.scope.registration.unregister).toHaveBeenCalledOnce();
    expect([...worker.caches.stores.keys()]).toEqual(["someone-else"]);
    expect(await page?.text()).toBe("<html>network</html>");
  });
});
