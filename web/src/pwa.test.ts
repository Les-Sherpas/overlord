import { serve } from "@overlord/api/testing/fakeOverlordd";
import { upgradeQuery } from "@overlord/api/upgrade/query";
import { toPending } from "@overlord/core/chat/cite";
import { draftKey } from "@overlord/core/chat/draft";
import { QueryClient } from "@tanstack/react-query";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { composerDrafts } from "@/features/chat/drafts";
import { lastReloadTarget, restoreAfterReload } from "@/lib/visitState";
import {
  canPromptInstall,
  captureInstallPrompt,
  isIos,
  isStandalone,
  offerReload,
  promptInstall,
  subscribeInstallPrompt,
} from "./pwa";
import { lastNotice, posted } from "./test/notices";

const UPGRADE = {
  check_error: null,
  checked_ts: 1_800_000_000,
  host_says: "Upgrade now installs the release on this server at once, with apt.",
  installs_now: true,
  log_tail: null,
  installed: "1.0.0",
  installed_commit: null,
  installed_why: null,
  latest: null,
  notes_url: null,
  outcome: null,
  workspace: "/perso/workspace",
  requested_ts: null,
  state: "current",
  target: null,
};

/** A `beforeinstallprompt` the owner answers with `outcome`. */
function installPrompt(outcome: "accepted" | "dismissed") {
  const event = new Event("beforeinstallprompt", { cancelable: true });
  const prompt = vi.fn(() => Promise.resolve());
  Object.assign(event, { prompt, userChoice: Promise.resolve({ outcome }) });
  return { event, prompt };
}

beforeAll(() => {
  captureInstallPrompt();
});

afterEach(() => {
  window.dispatchEvent(new Event("appinstalled"));
});

describe("the update reload", () => {
  const message = (data: unknown) => new MessageEvent("message", { data });
  const activated = (version: string) => message({ type: "overlord-sw-activated", version });
  const upgrade = (requested: number | null) =>
    ({
      "GET /api/upgrade": () => Response.json({ ...UPGRADE, last_requested_ts: requested }),
    }) as const;

  const chat = draftKey("test", "alpha");
  const excerpt = toPending({ excerpt: "quoted", source: { at: null, author: "user", key: null } });
  const draft = { caret: 0, cited: [excerpt], files: [], images: [], refs: [], text: "kept" };

  let queryClient: QueryClient;

  beforeEach(() => {
    window.sessionStorage.clear();
    queryClient = new QueryClient();
  });

  it("reloads once onto a newer build and records the build it reloaded for", async () => {
    serve(upgrade(null));
    offerReload("a1", queryClient)(activated("b2"));
    await vi.waitFor(() => expect(lastReloadTarget()).toBe("b2"));
    expect(posted()).toEqual([]);
  });

  it("does not reload when the page already runs the build the worker serves", async () => {
    vi.useFakeTimers();
    try {
      serve(upgrade(null));
      offerReload("a1", queryClient)(activated("a1"));
      offerReload("a1", queryClient)(message({ type: "something-else", version: "b2" }));
      offerReload("a1", queryClient)(message("overlord-sw-activated"));
      await vi.advanceTimersByTimeAsync(0);
      expect(lastReloadTarget()).toBeNull();
      expect(posted()).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("reads the upgrade's status afresh, into the cache its other readers share", async () => {
    serve(upgrade(null));
    queryClient.setQueryData(upgradeQuery.queryKey, {
      ...UPGRADE,
      last_requested_ts: 1,
    } as never);
    offerReload("a1", queryClient)(activated("b2"));
    await vi.waitFor(() =>
      expect(queryClient.getQueryData(upgradeQuery.queryKey)).toMatchObject({
        last_requested_ts: null,
      }),
    );
  });

  it("offers the reload, and does not loop, when this tab already reloaded for the build", async () => {
    serve(upgrade(null));
    window.sessionStorage.setItem("overlord.reloaded-for", "b2");
    offerReload("a1", queryClient)(activated("b2"));
    await vi.waitFor(() => expect(lastNotice()).toMatchObject({ title: "Update available" }));
  });

  it("carries the draft when the owner takes the reload offered after a stale page", async () => {
    serve(upgrade(null));
    window.sessionStorage.setItem("overlord.reloaded-for", "b2");
    composerDrafts.save(chat, draft);
    offerReload("a1", queryClient)(activated("b2"));
    await vi.waitFor(() => expect(lastNotice()?.action?.label).toBe("Reload"));
    lastNotice()?.action?.run();
    await vi.waitFor(() =>
      expect(
        JSON.parse(window.sessionStorage.getItem("overlord.composer-carry") ?? "null"),
      ).toEqual([expect.objectContaining({ key: chat })]),
    );

    composerDrafts.clearVisit();
    restoreAfterReload();
    expect(composerDrafts.load(chat)).toMatchObject({
      cited: [{ excerpt: "quoted" }],
      text: "kept",
    });
  });

  it("does not reload a requested update while the new composer text cannot be read by an older build", async () => {
    const reload = vi.fn();
    vi.stubGlobal("location", { reload });
    serve(upgrade(Math.ceil(performance.timeOrigin / 1000)));
    composerDrafts.save(chat, draft);
    const setItem = Storage.prototype.setItem;
    const reject = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (
      this: Storage,
      key,
      value,
    ) {
      if (this === window.localStorage && key === `overlord.composer-draft:${chat}`) {
        throw new DOMException("Storage full", "QuotaExceededError");
      }
      setItem.call(this, key, value);
    });
    const updated = { ...draft, text: "edited since the last save" };
    composerDrafts.save(chat, updated);
    offerReload("a1", queryClient)(activated("b2"));

    await vi.waitFor(() =>
      expect(lastNotice()).toMatchObject({
        action: { label: "Reload" },
        body: "Reload paused to protect your drafts. Try Reload again.",
      }),
    );
    expect(reload).not.toHaveBeenCalled();
    expect(lastReloadTarget()).toBeNull();
    expect(composerDrafts.load(chat)).toEqual(updated);

    reject.mockRestore();
    lastNotice()?.action?.run();
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
    expect(lastReloadTarget()).toBe("b2");
    composerDrafts.clearVisit();
    restoreAfterReload();
    expect(composerDrafts.load(chat)).toMatchObject({
      cited: [{ excerpt: "quoted" }],
      text: updated.text,
    });
  });

  it("stays on this page when the tab refuses a requested update, then carries the draft on retry", async () => {
    const reload = vi.fn();
    vi.stubGlobal("location", { reload });
    serve(upgrade(Math.ceil(performance.timeOrigin / 1000)));
    composerDrafts.save(chat, draft);
    const reject = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("Storage full", "QuotaExceededError");
    });
    offerReload("a1", queryClient)(activated("b2"));

    await vi.waitFor(() =>
      expect(lastNotice()).toMatchObject({
        action: { label: "Reload" },
        body: "Reload paused to protect your drafts. Try Reload again.",
      }),
    );
    expect(reload).not.toHaveBeenCalled();
    expect(lastReloadTarget()).toBeNull();
    expect(composerDrafts.load(chat)?.cited).toEqual([excerpt]);

    reject.mockRestore();
    lastNotice()?.action?.run();
    await vi.waitFor(() => expect(reload).toHaveBeenCalledTimes(1));
    expect(lastReloadTarget()).toBe("b2");
    composerDrafts.clearVisit();
    restoreAfterReload();
    expect(composerDrafts.load(chat)).toMatchObject({
      cited: [{ excerpt: "quoted" }],
      text: "kept",
    });
  });
});

describe("the install prompt", () => {
  it("is held back from the browser's own banner and shown when asked", async () => {
    const { event, prompt } = installPrompt("accepted");
    window.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(canPromptInstall()).toBe(true);
    await expect(promptInstall()).resolves.toBe(true);
    expect(prompt).toHaveBeenCalledOnce();
  });

  it("is spent once shown, accepted or not", async () => {
    window.dispatchEvent(installPrompt("dismissed").event);
    await expect(promptInstall()).resolves.toBe(false);
    expect(canPromptInstall()).toBe(false);
    await expect(promptInstall()).resolves.toBe(false);
  });

  it("is forgotten once the app is installed", () => {
    window.dispatchEvent(installPrompt("accepted").event);
    window.dispatchEvent(new Event("appinstalled"));
    expect(canPromptInstall()).toBe(false);
  });
});

describe("the install prompt's subscribers", () => {
  it("hear it come, be spent and be forgotten, until they unsubscribe", async () => {
    const heard = vi.fn();
    const stop = subscribeInstallPrompt(heard);
    window.dispatchEvent(installPrompt("accepted").event);
    expect(heard).toHaveBeenCalledTimes(1);
    await promptInstall();
    expect(heard).toHaveBeenCalledTimes(2);
    stop();
    window.dispatchEvent(new Event("appinstalled"));
    expect(heard).toHaveBeenCalledTimes(2);
  });
});

describe("where the page runs", () => {
  const agent = (userAgent: string, maxTouchPoints = 0) =>
    vi.stubGlobal("navigator", { maxTouchPoints, userAgent });

  it("knows an iPhone, an iPad, and an iPad that says it is a Mac, from a desktop Mac", () => {
    agent("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)");
    expect(isIos()).toBe(true);
    agent("Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X)");
    expect(isIos()).toBe(true);
    agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", 5);
    expect(isIos()).toBe(true);
    agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", 0);
    expect(isIos()).toBe(false);
    agent("Mozilla/5.0 (X11; Linux x86_64)");
    expect(isIos()).toBe(false);
  });

  it("is standalone as an installed app, by Safari's flag or by the display mode, not in a tab", () => {
    const mode = (matches: boolean) =>
      vi.stubGlobal(
        "matchMedia",
        vi.fn((query: string) => ({ matches: matches && query.includes("standalone") })),
      );
    mode(false);
    expect(isStandalone()).toBe(false);
    mode(true);
    expect(isStandalone()).toBe(true);
    mode(false);
    Object.defineProperty(navigator, "standalone", { configurable: true, value: true });
    try {
      expect(isStandalone()).toBe(true);
    } finally {
      Reflect.deleteProperty(navigator, "standalone");
    }
  });
});
