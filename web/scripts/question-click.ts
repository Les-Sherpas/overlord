/// <reference lib="dom" />
/** `bun scripts/question-click.ts <storybook-static-dir|dev-url>`: native clicks during Questions entrances. */
import assert from "node:assert/strict";
import { chromium, type JSHandle, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

const TIMEOUT = 4_000;
const VALUE_ROW = '[data-reader-row="ask:41"]';
const SEND = '[data-question="export-cap"] button[type="submit"]';
const DISMISS = '[data-question="export-cap"] button[type="button"]';
const DONE = '[data-question="unlock-vault"] [data-reader-primary]';
const SHEET = '[data-slot="sheet-content"]';
const COLUMN = "div:has(> aside[data-dock])";
const TAB = '[role="tabpanel"]';
const READER = '[data-surface="reader"]';
const ITEM = "div:has(> section[aria-labelledby])";

type Arrival = JSHandle<{
  read: (duringPress?: boolean) => {
    bounds: number[];
    button: Element;
    x: number;
    y: number;
    width: number;
    height: number;
  } | null;
  first: () => number[] | null;
  pinned: () => { fade: Element; animations: Animation[] } | null;
}>;

/** Start before the trigger: a locator first seen after the entrance could miss the entire slide. */
function observeArrival(page: Page, selector: string, fadeSelector: string): Promise<Arrival> {
  return page.evaluateHandle(
    ({ selector, fadeSelector }) => {
      const read = (duringPress = false) => {
        const button = document.querySelector(selector);
        if (button === null) {
          return null;
        }
        const { x, y, width, height } = button.getBoundingClientRect();
        // Event-time capture can see the atom's exact 1px press feedback, even at the release.
        const nudged =
          duringPress &&
          button.classList.contains("active:not-aria-[haspopup]:translate-y-px") &&
          getComputedStyle(button).translate === "0px 1px";
        const bounds = [x, nudged ? y - 1 : y, width, height].map((n) => Math.round(n * 100) / 100);
        return { bounds, button, x, y, width, height };
      };
      let first: number[] | null = null;
      let pinned: { fade: Element; animations: Animation[] } | null = null;
      const pin = (fade: Element) => {
        const animations = fade.getAnimations().filter((a) => a.playState === "running");
        if (animations.length === 0) {
          requestAnimationFrame(() => pin(fade));
          return;
        }
        // Seek the real entrance before Playwright sends input; never wait for an actionable settled frame.
        for (const animation of animations) {
          const timing = animation.effect?.getTiming();
          if (typeof timing?.duration !== "number") {
            throw new Error("expected a finite entrance animation");
          }
          animation.pause();
          animation.currentTime = (timing.delay ?? 0) + timing.duration * 0.43;
        }
        pinned = { fade, animations };
      };
      const observer = new MutationObserver(() => {
        const seen = read();
        if (seen === null) {
          return;
        }
        first = seen.bounds;
        observer.disconnect();
        const fade = seen.button.closest(fadeSelector);
        if (fade === null) {
          throw new Error(`expected ${fadeSelector} around the arriving action`);
        }
        pin(fade);
      });
      observer.observe(document.body, { childList: true, subtree: true });
      return { read, first: () => first, pinned: () => pinned };
    },
    { selector, fadeSelector },
  );
}

function sampleIncoming(page: Page, arrival: Arrival) {
  return page.waitForFunction(
    ({ read, pinned }) => {
      const target = read();
      const phase = pinned();
      if (target === null || phase === null) {
        return null;
      }
      const { bounds, button, x, y, width, height } = target;
      const hitX = x + width * 0.83;
      const hitY = y + height * 0.83;
      const inFade = () => {
        const opacity = Number(getComputedStyle(phase.fade).opacity);
        return opacity >= 0.28 && opacity < 1;
      };
      if (!inFade() || !button.contains(document.elementFromPoint(hitX, hitY))) {
        return null;
      }
      let down: number[] | null = null;
      let up: number[] | null = null;
      button.addEventListener(
        "pointerdown",
        (event) => {
          if (event.isTrusted && inFade()) {
            down = read(true)?.bounds ?? null;
          }
        },
        { once: true },
      );
      button.addEventListener(
        "pointerup",
        (event) => {
          if (event.isTrusted) {
            up = read(true)?.bounds ?? null;
          }
        },
        { once: true },
      );
      return { bounds, hitX, hitY, down: () => down, up: () => up };
    },
    arrival,
    { timeout: TIMEOUT },
  );
}

async function clickIncoming(page: Page, arrival: Arrival) {
  const sample = await sampleIncoming(page, arrival);
  const press = await sample.evaluate(
    (seen) => seen && { bounds: seen.bounds, x: seen.hitX, y: seen.hitY },
  );
  assert(press !== null);
  await page.mouse.move(press.x, press.y);
  await page.mouse.down();
  const down = await sample.evaluate((seen) => seen?.down());
  assert(down != null, "trusted pointerdown must reach the action during its fade");
  await arrival.evaluate(({ pinned }) => {
    for (const animation of pinned()?.animations ?? []) {
      animation.play();
    }
  });
  // Hold in one place until settled: locator.click would wait out the motion before ever pressing.
  const settledBounds = await settledHitBounds(page, arrival);
  const firstBounds = await arrival.evaluate(({ first }) => first());
  assert(firstBounds !== null, "must have sampled the action as it mounted");
  await page.mouse.up();
  const up = await sample.evaluate((seen) => seen?.up());
  assert(up != null, "trusted pointerup must reach the same action");
  assert.deepEqual(firstBounds, settledBounds, "the hit target moved after entering");
  assert.deepEqual(press.bounds, settledBounds, "the hit target moved before the press");
  assert.deepEqual(down, settledBounds, "the hit target moved at pointerdown");
  assert.deepEqual(up, settledBounds, "the hit target moved at pointerup");
}

async function settledHitBounds(page: Page, arrival: Arrival) {
  const rest = await page.waitForFunction(
    ({ read }) => {
      const rail = document.querySelector('[data-slot="sidebar-gap"]');
      if (rail?.getAnimations().some((animation) => animation.playState === "running")) {
        return null;
      }
      const target = read(true);
      if (target === null) {
        return null;
      }
      for (
        let parent = target.button.parentElement;
        parent !== null;
        parent = parent.parentElement
      ) {
        const style = getComputedStyle(parent);
        if (style.opacity !== "1" || style.transform !== "none" || style.translate !== "none") {
          return null;
        }
      }
      if (target.button.getAnimations().some((animation) => animation.playState === "running")) {
        return null;
      }
      return target.bounds;
    },
    arrival,
    { timeout: TIMEOUT },
  );
  return rest.jsonValue();
}

const source = process.argv[2];
assert(source !== undefined, "pass a Storybook build directory or local dev URL");
const server = source.startsWith("http://") ? null : serveStorybook(source);
const browser = await chromium.launch();
async function runStory(width: number, story: string, run: (page: Page) => Promise<void>) {
  const page = await browser.newPage({ viewport: { height: 900, width } });
  try {
    const url = new URL("/iframe.html", server?.url ?? source);
    url.searchParams.set("id", `organisms-questions-questionstab--${story}`);
    url.searchParams.set("viewMode", "story");
    await page.goto(url.href);
    await page.getByRole("button", { name: /Open value question|asks waiting on you/u }).waitFor();
    // The launcher alone uses the mono UI face. Load the card's sans face before measuring its controls.
    await page.evaluate(async () => {
      const family = getComputedStyle(document.documentElement).getPropertyValue("--font-sans");
      await document.fonts.load(`500 12px ${family}`, "Send Dismiss… Done");
      await document.fonts.ready;
    });
    await run(page);
  } finally {
    await page.close();
  }
}

try {
  for (const width of [375, 1024, 1440]) {
    for (const [action, selector] of [
      ["Send", SEND],
      ["Dismiss…", DISMISS],
    ] as const) {
      await runStory(width, "open-value-reader", async (page) => {
        const arrival = await observeArrival(page, selector, width === 375 ? SHEET : COLUMN);
        await page.getByRole("button", { name: "Open value question" }).click();
        await clickIncoming(page, arrival);
        const undo = page.getByRole("button", { exact: true, name: "Undo" });
        if (action === "Dismiss…") {
          await page.getByRole("button", { exact: true, name: "Keep the ask" }).waitFor({
            timeout: TIMEOUT,
          });
          assert.equal(await undo.count(), 0, "opening confirmation must not answer");
          await page.getByRole("button", { exact: true, name: "Decline" }).click();
        }
        await undo.waitFor({ timeout: TIMEOUT });
        console.log(
          `${width}px folded dock: one ${action} click ${action === "Send" ? "queued the answer" : "opened confirmation"}`,
        );
      });
    }
  }
  await runStory(1440, "open-reader-from-list", async (page) => {
    const row = await observeArrival(page, VALUE_ROW, TAB);
    const send = await observeArrival(page, SEND, READER);
    const done = await observeArrival(page, DONE, ITEM);
    await page.getByRole("button", { name: /2 asks waiting on you/u }).click();
    await clickIncoming(page, row);
    await clickIncoming(page, send);
    await clickIncoming(page, done);
    await page.getByText("Nothing waits on you.").waitFor({ timeout: TIMEOUT });
    await page.getByRole("button", { exact: true, name: "Undo" }).waitFor({ timeout: TIMEOUT });
    console.log(
      "1440px open dock: one click each opened the list row, sent the value, and answered Done",
    );
  });
} finally {
  await browser.close();
  server?.stop();
}
