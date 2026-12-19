/// <reference lib="dom" />
// The DOM types: the callbacks given to `evaluate` run in the page.
/**
 * `bun scripts/lens-scroll.ts <storybook-static-dir>`: the chat keeps scrolling when the pointer is over a lens, measured
 * in Chromium. A lens is a sandboxed frame, and a gesture over a frame goes to the frame first. For a diagram lens and
 * a diagram in a scroller that contains its overscroll, and a lens with a table wider than the chat
 * (`Organisms/Chat/LensMessage`'s `DiagramInLog`, `ContainedDiagramInLog` and `WideTableInLog`, each in a
 * short scrolling `role="log"`): at the desk the wheel over the frame scrolls the log down and up, and for the wide table
 * a sideways wheel scrolls the table, not the log; on a phone (390×844) a finger's swipe over the frame scrolls the log
 * and a sideways swipe scrolls the table. The lens frame is served with the CSP overlordd sends it
 * (`LENS_FRAME_CSP`), as the real app does, so the frame's scripts and styles run under it. Exits non-zero naming every
 * case that did not move.
 */
import process from "node:process";
import { LENS_FRAME_CSP, LENS_FRAME_URL } from "@overlord/core/lenses/frame";
import { type CDPSession, chromium, type Frame, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

const DIAGRAM = "organisms-chat-lensmessage--diagram-in-log";
const CONTAINED = "organisms-chat-lensmessage--contained-diagram-in-log";
const WIDE_TABLE = "organisms-chat-lensmessage--wide-table-in-log";

/** How far each gesture asks the view to move, in CSS pixels: well under the log's height. */
const STEP_PX = 150;
/** The moves a swipe is cut into: a finger drags, it does not jump. */
const SWIPE_STEPS = 12;

type Size = { readonly name: string; readonly width: number; readonly height: number };
const DESK: Size = { height: 800, name: "1280×800", width: 1280 };
const PHONE: Size = { height: 844, name: "390×844", width: 390 };

const LOG = "[role='log']";

type Lens = { readonly frame: Frame; readonly x: number; readonly y: number };

/** The log's scroll position. */
const logTop = (page: Page): Promise<number> =>
  page.evaluate((selector) => (document.querySelector(selector) as HTMLElement).scrollTop, LOG);

/**
 * The lens once drawn (its frame has reported its height), the log scrolled so the frame sits in the middle of it, and the
 * frame's centre on the page: where a gesture is aimed.
 */
async function lensInLog(page: Page, content: string): Promise<Lens> {
  const element = page.locator(`${LOG} iframe`);
  await element.waitFor({ timeout: 20_000 });
  const frame = await (await element.elementHandle())?.contentFrame();
  if (frame == null) {
    throw new Error("the lens's frame has no page");
  }
  await frame.waitForSelector(content, { timeout: 20_000 });
  const centre = () =>
    page.evaluate((selector) => {
      const log = document.querySelector(selector) as HTMLElement;
      const box = (log.querySelector("iframe") as HTMLElement).getBoundingClientRect();
      const view = log.getBoundingClientRect();
      log.scrollTop += box.top + box.height / 2 - (view.top + view.height / 2);
    }, LOG);
  // In view first: the browser does not render a frame outside the view, so it reports no height there.
  await centre();
  // The frame is 96px tall until it reports its content's height.
  await page
    .waitForFunction(
      () => (document.querySelector("[role='log'] iframe") as HTMLElement).offsetHeight > 120,
      null,
      { timeout: 20_000 },
    )
    .catch(async () => {
      throw new Error(
        `the lens's frame never grew past its first height (${await element.evaluate((e) => (e as HTMLElement).offsetHeight)}px; the page heard ${await page.evaluate(() => JSON.stringify(Reflect.get(window, "lensMessages")))})`,
      );
    });
  await centre();
  const box = await element.boundingBox();
  const view = await page.locator(LOG).boundingBox();
  if (box === null || view === null) {
    throw new Error("the lens's frame or the log has no box");
  }
  // The part of the frame inside the log: the frame may be taller than the log is.
  const top = Math.max(box.y, view.y);
  const bottom = Math.min(box.y + box.height, view.y + view.height);
  return { frame, x: box.x + Math.min(box.width, view.width) / 2, y: (top + bottom) / 2 };
}

/** A finger down at (x, y) that drags by (dx, dy) in `SWIPE_STEPS` moves, then lifts. */
async function swipe(
  cdp: CDPSession,
  from: { readonly x: number; readonly y: number },
  by: { readonly dx: number; readonly dy: number },
): Promise<void> {
  const { x, y } = from;
  const { dx, dy } = by;
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", at: number, along: number) =>
    cdp.send("Input.dispatchTouchEvent", {
      touchPoints: type === "touchEnd" ? [] : [{ x: along, y: at }],
      type,
    });
  await touch("touchStart", y, x);
  for (let step = 1; step <= SWIPE_STEPS; step++) {
    await touch("touchMove", y + (dy * step) / SWIPE_STEPS, x + (dx * step) / SWIPE_STEPS);
  }
  await touch("touchEnd", y, x);
}

/** Waits for `moved` to hold, up to two seconds; the browser lands a gesture a frame or two later. */
async function settles(page: Page, moved: () => Promise<boolean>): Promise<boolean> {
  const until = Date.now() + 2_000;
  while (Date.now() < until) {
    if (await moved()) {
      return true;
    }
    await page.waitForTimeout(50);
  }
  return moved();
}

/** At the desk: the wheel over the frame scrolls the log down, then up; sideways it scrolls a wide table instead. */
async function desk(page: Page, story: string): Promise<string[]> {
  const out: string[] = [];
  const wide = story === WIDE_TABLE;
  const { frame, x, y } = await lensInLog(page, wide ? "table" : "svg");
  await page.mouse.move(x, y);
  const start = await logTop(page);
  await page.mouse.wheel(0, STEP_PX);
  if (!(await settles(page, async () => (await logTop(page)) >= start + STEP_PX / 2))) {
    out.push(`a wheel down over the lens moved the log from ${start} to ${await logTop(page)}`);
  }
  const down = await logTop(page);
  await page.mouse.wheel(0, -STEP_PX);
  if (!(await settles(page, async () => (await logTop(page)) <= down - STEP_PX / 2))) {
    out.push(`a wheel up over the lens moved the log from ${down} to ${await logTop(page)}`);
  }
  if (wide) {
    // The wheels above moved the log: aim again.
    const again = await lensInLog(page, "table");
    await page.mouse.move(again.x, again.y);
    const before = await logTop(page);
    await page.mouse.wheel(STEP_PX, 0);
    const scrolled = await settles(
      page,
      async () => (await frame.evaluate(() => document.body.scrollLeft)) > 0,
    );
    if (!scrolled) {
      out.push("a sideways wheel over the wide table did not scroll the table");
    }
    if ((await logTop(page)) !== before) {
      out.push("a sideways wheel over the wide table scrolled the log");
    }
  }
  return out;
}

/** On a phone: a swipe up over the frame scrolls the log, and a sideways swipe scrolls a wide table. */
async function phone(page: Page, story: string): Promise<string[]> {
  const out: string[] = [];
  const wide = story === WIDE_TABLE;
  const { frame, x, y } = await lensInLog(page, wide ? "table" : "svg");
  const cdp = await page.context().newCDPSession(page);
  const start = await logTop(page);
  await swipe(cdp, { x, y }, { dx: 0, dy: -STEP_PX });
  if (!(await settles(page, async () => (await logTop(page)) >= start + STEP_PX / 2))) {
    out.push(`a swipe up over the lens moved the log from ${start} to ${await logTop(page)}`);
  }
  if (wide) {
    // The first swipe's fling is over before the next gesture is measured.
    await page.waitForTimeout(1_500);
    // The first swipe moved the log: aim again.
    const again = await lensInLog(page, "table");
    const before = await logTop(page);
    await swipe(cdp, { x: again.x + STEP_PX, y: again.y }, { dx: -STEP_PX, dy: 0 });
    const scrolled = await settles(
      page,
      async () => (await frame.evaluate(() => document.body.scrollLeft)) > 0,
    );
    if (!scrolled) {
      const dims = await frame.evaluate(
        () =>
          `body ${document.body.scrollWidth}/${document.body.clientWidth}, window ${innerWidth}, x=${document.body.scrollLeft}`,
      );
      out.push(`a sideways swipe over the wide table did not scroll the table (${dims})`);
    }
    if ((await logTop(page)) !== before) {
      out.push("a sideways swipe over the wide table scrolled the log");
    }
  }
  return out;
}

async function main(dir: string): Promise<number> {
  const server = serveStorybook(dir, (path) =>
    path === LENS_FRAME_URL ? { "Content-Security-Policy": LENS_FRAME_CSP } : {},
  );
  const browser = await chromium.launch();
  const failed: string[] = [];
  try {
    for (const story of [DIAGRAM, CONTAINED, WIDE_TABLE]) {
      for (const [size, touch] of [[DESK, false] as const, [PHONE, true] as const]) {
        const context = await browser.newContext({
          deviceScaleFactor: 1,
          hasTouch: touch,
          isMobile: touch,
          viewport: { height: size.height, width: size.width },
        });
        const page = await context.newPage();
        await page.addInitScript(() => {
          const seen: string[] = [];
          Object.assign(window, { lensMessages: seen });
          addEventListener("message", (e) => seen.push(String(e.data?.kind)));
        });
        await page.goto(`${server.url}iframe.html?id=${story}&viewMode=story`);
        const name = `${story} at ${size.name}`;
        const problems = await (touch ? phone(page, story) : desk(page, story)).catch(
          (thrown: unknown) => [String(thrown)],
        );
        console.log(`${problems.length === 0 ? "ok  " : "FAIL"} ${name}`);
        failed.push(...problems.map((p) => `${name}: ${p}`));
        await context.close();
      }
    }
  } finally {
    await browser.close();
    await server.stop(true);
  }
  for (const line of failed) {
    console.error(line);
  }
  if (failed.length > 0) {
    console.error(
      `${failed.length} lens scroll failure(s): the chat must scroll with the pointer over a lens`,
    );
    return 1;
  }
  return 0;
}

const [dir] = process.argv.slice(2);
if (dir === undefined) {
  console.error("usage: bun scripts/lens-scroll.ts <storybook-static-dir>");
  process.exit(2);
}
process.exit(await main(dir));
