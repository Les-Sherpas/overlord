/// <reference lib="dom" />
/** `bun scripts/question-click.ts <storybook-static-dir|dev-url>`: one native click while Questions opens. */
import assert from "node:assert/strict";
import { chromium, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

const STORY = "/iframe.html?id=organisms-questions-questionstab--open-value-reader&viewMode=story";
const TIMEOUT = 4_000;
type Action = "Send" | "Dismiss…";

async function clickDuringOpening(page: Page, action: Action, inSheet: boolean) {
  // Observe from before the launcher click. Sampling just before the mouse press can miss a column that already slid.
  const entrance = await page.evaluateHandle(() => {
    let firstLeft: number | null = null;
    const observer = new MutationObserver(() => {
      const card = document.querySelector("[data-question]");
      if (card !== null) {
        firstLeft = card.getBoundingClientRect().left;
        observer.disconnect();
      }
    });
    observer.observe(document.body, { childList: true, subtree: true });
    return () => firstLeft;
  });
  await page.getByRole("button", { name: "Open value question" }).click();
  const button = page.getByRole("tabpanel", { name: "Questions" }).getByRole("button", {
    exact: true,
    name: action,
  });
  const target = await button.elementHandle({ timeout: TIMEOUT });
  assert.equal(
    await target.evaluate((el) => el.closest('[data-slot="sheet-content"]') !== null),
    inSheet,
    "the reader must open in the expected dock presentation",
  );
  const point = await page.waitForFunction(
    (el) => {
      const rect = el.getBoundingClientRect();
      const x = rect.left + rect.width * 0.83;
      const y = rect.top + rect.height / 2;
      const sheet = el.closest('[data-slot="sheet-content"]');
      const opacity = sheet === null ? 1 : Number(getComputedStyle(sheet).opacity);
      if (
        !el.contains(document.elementFromPoint(x, y)) ||
        (sheet !== null && (opacity < 0.28 || opacity === 1))
      ) {
        return null;
      }
      // Pin the sampled phone frame through pointerdown so a busy runner cannot press it after the entrance.
      for (const animation of sheet?.getAnimations() ?? []) {
        animation.pause();
      }
      return { x, y };
    },
    target,
    { timeout: TIMEOUT },
  );
  const coordinates = await point.jsonValue();
  assert(coordinates !== null);
  const { x, y } = coordinates;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await target.evaluate((el) => {
    for (const animation of el.closest('[data-slot="sheet-content"]')?.getAnimations() ?? []) {
      animation.play();
    }
  });
  // Keep the pointer still between press and release; Playwright's locator.click waits out moving hitboxes.
  await page.waitForFunction(
    (el) => {
      const rail = document.querySelector('[data-slot="sidebar-gap"]');
      if (rail?.getAnimations().some((animation) => animation.playState === "running")) {
        return false;
      }
      for (let parent = el.parentElement; parent !== null; parent = parent.parentElement) {
        const style = getComputedStyle(parent);
        if (style.opacity !== "1" || style.transform !== "none" || style.translate !== "none") {
          return false;
        }
      }
      return true;
    },
    target,
    { timeout: TIMEOUT },
  );
  const firstLeft = await entrance.evaluate((read) => read());
  assert(firstLeft !== null, "must have observed the reader at mount");
  const settledLeft = await target.evaluate(
    (el) => el.closest("[data-question]")?.getBoundingClientRect().left,
  );
  await page.mouse.up();
  assert.equal(firstLeft, settledLeft, "the reader moved while the dock opened");
}

const source = process.argv[2];
assert(source !== undefined, "pass a Storybook build directory or local dev URL");
const server = source.startsWith("http://") ? null : serveStorybook(source);
const url = new URL(STORY, server?.url ?? source).href;
const browser = await chromium.launch();
try {
  for (const width of [375, 1024, 1440]) {
    for (const action of ["Send", "Dismiss…"] as const) {
      const page = await browser.newPage({ viewport: { height: 900, width } });
      try {
        // Sample the sheet mid-transition independent of CI load, without changing its hit testing.
        const cdp = await page.context().newCDPSession(page);
        await cdp.send("Animation.enable");
        await cdp.send("Animation.setPlaybackRate", { playbackRate: 0.15 });
        await page.goto(url);
        await page.getByRole("button", { name: "Open value question" }).waitFor();
        await page.evaluate(() => document.fonts.ready.then(() => undefined));
        await clickDuringOpening(page, action, width === 375);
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
          `${width}px: one ${action} click ${action === "Send" ? "queued the answer" : "opened confirmation"}`,
        );
      } catch (error) {
        throw new Error(`${width}px: first ${action} click did not complete`, { cause: error });
      } finally {
        await page.close();
      }
    }
  }
} finally {
  await browser.close();
  server?.stop();
}
