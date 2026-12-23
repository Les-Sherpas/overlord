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

type Arrival = JSHandle<{
  read: () => {
    bounds: number[];
    button: Element;
    x: number;
    y: number;
    width: number;
    height: number;
  } | null;
  first: () => number[] | null;
}>;

/** Start before the trigger: a locator first seen after the entrance could miss the entire slide. */
function observeArrival(page: Page, selector: string): Promise<Arrival> {
  return page.evaluateHandle((selector) => {
    const read = () => {
      const button = document.querySelector(selector);
      if (button === null) {
        return null;
      }
      const { x, y, width, height } = button.getBoundingClientRect();
      // The button's own 1px pressed feedback is intentional. Strip it, not any ancestor's translation.
      const pressY = Number.parseFloat(getComputedStyle(button).translate.split(" ")[1] ?? "0");
      const bounds = [x, y - pressY, width, height].map((n) => Math.round(n * 100) / 100);
      return { bounds, button, x, y, width, height };
    };
    let first: number[] | null = null;
    const observer = new MutationObserver(() => {
      const seen = read();
      if (seen !== null) {
        first = seen.bounds;
        observer.disconnect();
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
    return { read, first: () => first };
  }, selector);
}

async function clickIncoming(page: Page, arrival: Arrival, inSheet = false) {
  const sample = await page.waitForFunction(
    ({ arrival, inSheet }) => {
      const read = arrival.read();
      if (read === null) {
        return null;
      }
      const { bounds, button, x, y, width, height } = read;
      const hitX = x + width * 0.83;
      const hitY = y + height * 0.83;
      const sheet = button.closest('[data-slot="sheet-content"]');
      if ((sheet !== null) !== inSheet || !button.contains(document.elementFromPoint(hitX, hitY))) {
        return null;
      }
      if (sheet !== null) {
        const opacity = Number(getComputedStyle(sheet).opacity);
        if (opacity < 0.28 || opacity === 1) {
          return null;
        }
        // Pin the phone fade at a visible frame through pointerdown even on a busy runner.
        for (const animation of sheet.getAnimations()) {
          animation.pause();
        }
      }
      return { bounds, hitX, hitY };
    },
    { arrival, inSheet },
    { timeout: TIMEOUT },
  );
  const press = await sample.jsonValue();
  assert(press !== null);
  await page.mouse.move(press.hitX, press.hitY);
  await page.mouse.down();
  await arrival.evaluate(({ read }) => {
    const sheet = read()?.button.closest('[data-slot="sheet-content"]');
    for (const animation of sheet?.getAnimations() ?? []) {
      animation.play();
    }
  });
  // Hold in one place until settled: locator.click would wait out the motion before ever pressing.
  const settledBounds = await settledHitBounds(page, arrival);
  const firstBounds = await arrival.evaluate(({ first }) => first());
  assert(firstBounds !== null, "must have sampled the action as it mounted");
  await page.mouse.up();
  assert.deepEqual(firstBounds, settledBounds, "the hit target moved after entering");
  assert.deepEqual(press.bounds, settledBounds, "the hit target moved between press and release");
}

async function settledHitBounds(page: Page, arrival: Arrival) {
  const rest = await page.waitForFunction(
    ({ read }) => {
      const rail = document.querySelector('[data-slot="sidebar-gap"]');
      if (rail?.getAnimations().some((animation) => animation.playState === "running")) {
        return null;
      }
      const target = read();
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
    if (width === 375) {
      // Only slow the sheet's CSS entrance. Motion schedules the desktop fades against real time.
      const cdp = await page.context().newCDPSession(page);
      await cdp.send("Animation.enable");
      await cdp.send("Animation.setPlaybackRate", { playbackRate: 0.15 });
    }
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
        const arrival = await observeArrival(page, selector);
        await page.getByRole("button", { name: "Open value question" }).click();
        await clickIncoming(page, arrival, width === 375);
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
    const row = await observeArrival(page, VALUE_ROW);
    const send = await observeArrival(page, SEND);
    const done = await observeArrival(page, DONE);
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
