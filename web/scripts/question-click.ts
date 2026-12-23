/// <reference lib="dom" />
/** `bun scripts/question-click.ts <storybook-static-dir|dev-url>`: one native click while Questions opens. */
import assert from "node:assert/strict";
import { chromium, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

const STORY = "/iframe.html?id=organisms-questions-questionstab--open-value-reader&viewMode=story";
const TIMEOUT = 4_000;
type Action = "Send" | "Dismiss…";

async function clickDuringOpening(page: Page, action: Action) {
  await page.getByRole("button", { name: "Open value question" }).click();
  const button = page.getByRole("tabpanel", { name: "Questions" }).getByRole("button", {
    exact: true,
    name: action,
  });
  const target = await button.elementHandle({ timeout: TIMEOUT });
  const point = await page.waitForFunction(
    (el) => {
      const rect = el.getBoundingClientRect();
      const x = rect.left + rect.width * 0.83;
      const y = rect.top + rect.height / 2;
      const sheet = el.closest('[data-slot="sheet-content"]');
      return (sheet === null || Number(getComputedStyle(sheet).opacity) >= 0.28) &&
        el.contains(document.elementFromPoint(x, y))
        ? { x, y }
        : null;
    },
    target,
    { timeout: TIMEOUT },
  );
  const coordinates = await point.jsonValue();
  assert(coordinates !== null);
  const { x, y } = coordinates;
  await page.mouse.move(x, y);
  await page.mouse.down();
  // Keep the pointer still between press and release; Playwright's locator.click waits out moving hitboxes.
  await page.waitForFunction(
    (el) => {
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
  await page.mouse.up();
}

const source = process.argv[2];
assert(source !== undefined, "pass a Storybook build directory or local dev URL");
const server = source.startsWith("http://") ? null : serveStorybook(source);
const url = new URL(STORY, server?.url ?? source).href;
const browser = await chromium.launch();
try {
  for (const width of [375, 1440]) {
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
        await clickDuringOpening(page, action);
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
