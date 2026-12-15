import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { registerServiceWorker, resetServiceWorker } from "./pwa";
import { BUILD_META, CACHE_PREFIX } from "./sw/render";

const HALF_HOUR_MS = 30 * 60 * 1000;

type Registration = { update: ReturnType<typeof vi.fn>; unregister: ReturnType<typeof vi.fn> };

function registration(): Registration {
  return { unregister: vi.fn(async () => true), update: vi.fn(async () => undefined) };
}

/** A `navigator.serviceWorker` whose `register` settles as `registering`. */
function stubWorkers(registering: Promise<Registration>, existing: Registration[] = []) {
  const workers = {
    addEventListener: vi.fn(),
    getRegistrations: vi.fn(async () => existing),
    register: vi.fn(() => registering),
    startMessages: vi.fn(),
  };
  Object.defineProperty(navigator, "serviceWorker", { configurable: true, value: workers });
  return workers;
}

function pageOfBuild(build: string | null) {
  document.head.innerHTML = build === null ? "" : `<meta name="${BUILD_META}" content="${build}">`;
}

beforeEach(() => {
  vi.stubEnv("DEV", false);
  vi.useFakeTimers();
  pageOfBuild("b1");
  window.history.pushState({}, "", "/");
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, "serviceWorker");
  document.head.innerHTML = "";
});

describe("registerServiceWorker", () => {
  it("registers the worker for the whole origin and listens for its messages", () => {
    const workers = stubWorkers(Promise.resolve(registration()));
    registerServiceWorker(new QueryClient());
    expect(workers.register).toHaveBeenCalledWith("/sw.js", { scope: "/" });
    expect(workers.addEventListener).toHaveBeenCalledWith("message", expect.any(Function));
    expect(workers.startMessages).toHaveBeenCalledOnce();
  });

  it("asks overlordd for a new build when the page comes back to view and every half hour", async () => {
    const one = registration();
    stubWorkers(Promise.resolve(one));
    registerServiceWorker(new QueryClient());
    await vi.advanceTimersByTimeAsync(0);
    expect(one.update).not.toHaveBeenCalled();

    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(one.update).not.toHaveBeenCalled();
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(one.update).toHaveBeenCalledTimes(1);

    await vi.advanceTimersByTimeAsync(HALF_HOUR_MS);
    expect(one.update).toHaveBeenCalledTimes(2);
  });

  it("goes on when overlordd is unreachable for an update check", async () => {
    const one = registration();
    one.update.mockRejectedValue(new Error("offline"));
    stubWorkers(Promise.resolve(one));
    registerServiceWorker(new QueryClient());
    await vi.advanceTimersByTimeAsync(HALF_HOUR_MS);
    expect(one.update).toHaveBeenCalledOnce();
  });

  it("warns, and carries on without a worker, when the registration fails", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    stubWorkers(Promise.reject(new Error("blocked")));
    registerServiceWorker(new QueryClient());
    await vi.advanceTimersByTimeAsync(0);
    expect(warn).toHaveBeenCalledWith("service worker registration failed", expect.any(Error));
  });

  it("registers nothing on the dev server, for a page that names no build, on /sw-reset, or without workers", () => {
    const workers = stubWorkers(Promise.resolve(registration()));
    vi.stubEnv("DEV", true);
    registerServiceWorker(new QueryClient());
    vi.stubEnv("DEV", false);
    pageOfBuild(null);
    registerServiceWorker(new QueryClient());
    pageOfBuild("b1");
    window.history.pushState({}, "", "/sw-reset");
    registerServiceWorker(new QueryClient());
    window.history.pushState({}, "", "/");
    Reflect.deleteProperty(navigator, "serviceWorker");
    registerServiceWorker(new QueryClient());
    expect(workers.register).not.toHaveBeenCalled();
  });
});

describe("resetServiceWorker", () => {
  const keys = [`${CACHE_PREFIX}b1`, "somebody-elses", `${CACHE_PREFIX}b0`];

  it("unregisters every worker and drops the shell caches, and only those", async () => {
    const [a, b] = [registration(), registration()];
    stubWorkers(Promise.resolve(a), [a, b]);
    const dropped: string[] = [];
    vi.stubGlobal("caches", {
      delete: vi.fn(async (key: string) => dropped.push(key) > 0),
      keys: vi.fn(async () => keys),
    });
    await resetServiceWorker();
    expect(a.unregister).toHaveBeenCalledOnce();
    expect(b.unregister).toHaveBeenCalledOnce();
    expect(dropped).toEqual([`${CACHE_PREFIX}b1`, `${CACHE_PREFIX}b0`]);
  });

  it("only unregisters the workers in a browser without caches", async () => {
    const [a] = [registration()];
    stubWorkers(Promise.resolve(a), [a]);
    expect("caches" in window).toBe(false);
    await resetServiceWorker();
    expect(a.unregister).toHaveBeenCalledOnce();
  });

  it("only drops the shell caches in a browser without workers", async () => {
    const dropped: string[] = [];
    vi.stubGlobal("caches", {
      delete: vi.fn(async (key: string) => dropped.push(key) > 0),
      keys: vi.fn(async () => keys),
    });
    expect("serviceWorker" in navigator).toBe(false);
    await resetServiceWorker();
    expect(dropped).toEqual([`${CACHE_PREFIX}b1`, `${CACHE_PREFIX}b0`]);
  });

  it("touches nothing in a browser with neither workers nor caches", async () => {
    expect("serviceWorker" in navigator || "caches" in window).toBe(false);
    await expect(resetServiceWorker()).resolves.toBeUndefined();
    expect("serviceWorker" in navigator || "caches" in window).toBe(false);
  });
});
