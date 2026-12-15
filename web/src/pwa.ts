/**
 * Overlord as an installed app: the service worker's registration and its update, and the browser's install prompt for
 * Settings' Install app pane. The worker itself is `sw/worker.js`. A page drawn by an older build than the one overlordd
 * serves reloads onto it (`@overlord/core/update/reload` decides when).
 */
import { upgradeQuery } from "@overlord/api/upgrade/query";
import { carryAskDrafts } from "@overlord/core/asks/drafts";
import {
  type PageState,
  pageBusy,
  reloadDecision,
  upgradedByHandSince,
} from "@overlord/core/update/reload";
import type { QueryClient } from "@tanstack/react-query";
import { composerDrafts } from "@/features/chat/drafts";
import { createListeners } from "@/lib/listeners";
import { postNotice } from "@/lib/notify";
import { tabStore } from "@/lib/storage";
import { BUILD_META, CACHE_PREFIX, SW_ACTIVATED } from "./sw/render";

/** The browser's install prompt (Chromium's `beforeinstallprompt`), not in the standard TypeScript lib. */
interface BeforeInstallPromptEvent extends Event {
  prompt(): Promise<void>;
  readonly userChoice: Promise<{ readonly outcome: "accepted" | "dismissed" }>;
}

/** How often an open page asks overlordd whether a new build shipped, besides each time it comes back to view. */
const UPDATE_CHECK_MS = 30 * 60 * 1000;

let deferred: BeforeInstallPromptEvent | null = null;
const { notify: changed, subscribe } = createListeners();

/**
 * Hold the browser's install prompt for the Install app pane instead of letting it show its own banner, and forget it
 * once the app is installed. Called once, before the first render.
 */
export function captureInstallPrompt(): void {
  window.addEventListener("beforeinstallprompt", (event) => {
    event.preventDefault();
    deferred = event as BeforeInstallPromptEvent;
    changed();
  });
  window.addEventListener("appinstalled", () => {
    deferred = null;
    changed();
  });
}

/** Whether the browser offered to install the app (Chromium on Android and desktop). */
export function canPromptInstall(): boolean {
  return deferred !== null;
}

/** Subscribe to the install prompt coming or going; returns the unsubscribe. */
export function subscribeInstallPrompt(listener: () => void): () => void {
  return subscribe(listener);
}

/** Show the browser's install dialog; true once the owner accepted. A prompt shows once, so it is spent either way. */
export async function promptInstall(): Promise<boolean> {
  const prompt = deferred;
  if (prompt === null) {
    return false;
  }
  deferred = null;
  changed();
  await prompt.prompt();
  return (await prompt.userChoice).outcome === "accepted";
}

/** Whether this page runs as the installed app rather than in a browser tab. */
export function isStandalone(): boolean {
  const ios = (navigator as Navigator & { readonly standalone?: boolean }).standalone === true;
  return ios || matchMedia("(display-mode: standalone)").matches;
}

/** Whether this is an iPhone or iPad, where only Safari's Share menu installs a web app. */
export function isIos(): boolean {
  const ipadAsMac = navigator.userAgent.includes("Macintosh") && navigator.maxTouchPoints > 1;
  return /iPad|iPhone|iPod/u.test(navigator.userAgent) || ipadAsMac;
}

/** The tab's record of the build it last reloaded onto, which keeps a reload that lands on a stale page from looping. */
const RELOADED_FOR = "overlord.reloaded-for";
/** How often a page that must not reload yet asks again. */
const DEFER_MS = 5_000;

let registration: ServiceWorkerRegistration | null = null;
let deferring = false;

/** Asks overlordd whether a new build shipped: the worker answers a new one at once (it skips the wait). */
export function checkForNewBuild(): void {
  registration?.update().catch(() => {
    // overlordd unreachable: the next check asks again.
  });
}

/**
 * A listener for the worker's messages: a worker that just took over says its build; a page drawn by another build
 * (`build`, from its `index.html`) reloads onto it, or offers the reload when it must not yet. The upgrade's status is
 * read through `queryClient`, under the key every other reader of it shares.
 */
export function offerReload(
  build: string,
  queryClient: QueryClient,
): (event: MessageEvent) => void {
  return (event) => {
    const data: unknown = event.data;
    if (
      typeof data !== "object" ||
      data === null ||
      !("type" in data) ||
      data.type !== SW_ACTIVATED ||
      !("version" in data) ||
      typeof data.version !== "string" ||
      data.version === build
    ) {
      return;
    }
    void answerNewBuild(build, data.version, queryClient);
  };
}

function pageState(): PageState {
  const active = document.activeElement;
  return {
    dialogOpen: document.querySelector('[role="dialog"], [role="alertdialog"]') !== null,
    hidden: document.visibilityState === "hidden",
    typing:
      active instanceof HTMLTextAreaElement ||
      active instanceof HTMLInputElement ||
      (active instanceof HTMLElement && active.isContentEditable),
    unkeptDraft: composerDrafts.unkept(),
  };
}

async function answerNewBuild(
  pageBuild: string,
  servedBuild: string,
  queryClient: QueryClient,
): Promise<void> {
  if (deferring) {
    return;
  }
  const byHand = await upgradedByHand(queryClient);
  const attempt = async (): Promise<void> => {
    const decision = reloadDecision({
      busy: pageBusy(pageState()),
      byHand,
      pageBuild,
      reloadedFor: tabStore.read(RELOADED_FOR),
      servedBuild,
    });
    if (decision === "reload" && (await reloadOnto(servedBuild))) {
      return;
    }
    if (decision === "stay") {
      postNotice({
        action: { label: "Reload", run: () => window.location.reload() },
        area: "App",
        body: "A new version of Overlord is ready.",
        cause: "system",
        key: "overlord-update",
        kind: "info",
        title: "Update available",
      });
      return;
    }
    deferring = true;
    window.setTimeout(() => {
      deferring = false;
      void attempt();
    }, DEFER_MS);
  };
  await attempt();
}

/** Whether the newest upgrade was a person's request made since this page loaded (an automatic one is not). */
async function upgradedByHand(queryClient: QueryClient): Promise<boolean> {
  try {
    // Fresh and asked once: the reload decision must not run on a cached status, nor wait out a retry.
    const status = await queryClient.fetchQuery({ ...upgradeQuery, retry: false, staleTime: 0 });
    return upgradedByHandSince(status.requested_by_hand_ts, performance.timeOrigin);
  } catch {
    return false;
  }
}

/** Keeps every draft across the reload, then reloads onto `servedBuild`; false when the tab's store refused them. */
async function reloadOnto(servedBuild: string): Promise<boolean> {
  const kept = (await composerDrafts.carry(tabStore)) && carryAskDrafts(tabStore);
  if (!kept) {
    return false;
  }
  tabStore.write(RELOADED_FOR, servedBuild);
  window.location.reload();
  return true;
}

/**
 * Register the service worker on a production build: the dev server has no worker (`import.meta.env.DEV`) and its
 * `index.html` names no build, so HMR and the fake overlordd see every request. The page then asks for a new build
 * when it comes back to view and every half hour, which is how an installed app that stays open hears of an upgrade.
 */
export function registerServiceWorker(queryClient: QueryClient): void {
  const build = document.querySelector(`meta[name="${BUILD_META}"]`)?.getAttribute("content");
  const resetting = window.location.pathname === "/sw-reset";
  if (import.meta.env.DEV || build == null || resetting || !("serviceWorker" in navigator)) {
    return;
  }
  const workers = navigator.serviceWorker;
  workers.addEventListener("message", offerReload(build, queryClient));
  workers.startMessages();
  workers
    .register("/sw.js", { scope: "/" })
    .then((reg) => {
      registration = reg;
      const check = (): void => {
        reg.update().catch(() => {
          // overlordd unreachable: the next check asks again.
        });
      };
      document.addEventListener("visibilitychange", () => {
        if (document.visibilityState === "visible") {
          check();
        }
      });
      window.setInterval(check, UPDATE_CHECK_MS);
    })
    .catch((thrown: unknown) => {
      // Not fatal: the app works without its worker, only not offline.
      console.warn("service worker registration failed", thrown);
    });
}

/**
 * The kill switch's page half (`/sw-reset`): every worker of this origin unregistered and every shell cache dropped,
 * so the next load comes from overlordd alone. The worker drops itself too when it sees `/sw-reset`; this covers a
 * page no worker controls.
 */
export async function resetServiceWorker(): Promise<void> {
  if ("serviceWorker" in navigator) {
    const registrations = await navigator.serviceWorker.getRegistrations();
    await Promise.all(registrations.map((registration) => registration.unregister()));
  }
  if ("caches" in window) {
    const keys = await caches.keys();
    await Promise.all(
      keys.filter((key) => key.startsWith(CACHE_PREFIX)).map((key) => caches.delete(key)),
    );
  }
}
