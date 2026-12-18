/**
 * `bun scripts/artifact-scroll.ts <storybook-static-dir>`: a long artifact scrolls inside the dock's Artifacts tab,
 * measured in Chromium. For an open review and an ended one (`Features/Artifacts/ArtifactPanel`'s `Long*InDock`), at two
 * desk sizes the wheel over the frame scrolls its page, and so does PageDown once the page is clicked; on a phone
 * (390×844, the dock a sheet) a finger's swipe does. An ended review's page is read-only, never inert: an inert frame
 * takes no wheel, key or touch, so it never scrolls. Exits non-zero naming every case whose page did not move.
 */
import process from "node:process";
import { type CDPSession, chromium, type Frame, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

/** How far each gesture asks the page to move, in CSS pixels: well under the long page's height. */
const STEP_PX = 600;
/** The moves a swipe is cut into: a finger drags, it does not jump. */
const SWIPE_STEPS = 12;

type Size = { readonly name: string; readonly width: number; readonly height: number };
const DESKS: readonly Size[] = [
  { height: 900, name: "1440×900", width: 1440 },
  { height: 768, name: "1024×768", width: 1024 },
];
const PHONE: Size = { height: 844, name: "390×844", width: 390 };

const STORIES = [
  "organisms-artifacts-artifactpanel--long-in-dock",
  "organisms-artifacts-artifactpanel--long-ended-in-dock",
] as const;

const FRAME = "iframe[title^='Artifact']";

/** The artifact's frame once its page is on show (its loading twin is inert), its window and its centre on the page. */
async function artifactFrame(page: Page): Promise<{ frame: Frame; x: number; y: number }> {
  const element = page.locator(`${FRAME}:not([inert])`);
  await element.waitFor({ timeout: 20_000 });
  const frame = await (await element.elementHandle())?.contentFrame();
  const box = await element.boundingBox();
  if (frame == null || box === null) {
    throw new Error("the artifact's frame has no page or no box");
  }
  await frame.waitForFunction(() => document.documentElement.scrollHeight > innerHeight * 2);
  return { frame, x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** The page's scroll after `gesture`, given time to land; the page starts at the top. */
async function movedBy(frame: Frame, gesture: () => Promise<void>): Promise<number> {
  await frame.evaluate(() => scrollTo(0, 0));
  await gesture();
  await frame.waitForFunction(() => scrollY > 0, null, { timeout: 2_000 }).catch(() => undefined);
  return await frame.evaluate(() => scrollY);
}

async function desk(page: Page): Promise<string[]> {
  const { frame, x, y } = await artifactFrame(page);
  const out: string[] = [];
  await page.mouse.move(x, y);
  if ((await movedBy(frame, () => page.mouse.wheel(0, STEP_PX))) === 0) {
    out.push("the wheel over the frame did not scroll its page");
  }
  const key = await movedBy(frame, async () => {
    await page.mouse.click(x, y);
    await page.keyboard.press("PageDown");
  });
  if (key === 0) {
    out.push("PageDown after a click in the page did not scroll it");
  }
  return out;
}

/** A finger down at (x, y) that drags up by `STEP_PX` in `SWIPE_STEPS` moves, then lifts. */
async function swipe(cdp: CDPSession, x: number, y: number): Promise<void> {
  const touch = (type: "touchStart" | "touchMove" | "touchEnd", at: number) =>
    cdp.send("Input.dispatchTouchEvent", {
      touchPoints: type === "touchEnd" ? [] : [{ x, y: at }],
      type,
    });
  await touch("touchStart", y);
  for (let step = 1; step <= SWIPE_STEPS; step++) {
    await touch("touchMove", y - (STEP_PX * step) / SWIPE_STEPS);
  }
  await touch("touchEnd", y);
}

async function phone(page: Page): Promise<string[]> {
  const { frame, x, y } = await artifactFrame(page);
  const cdp = await page.context().newCDPSession(page);
  const swiped = await movedBy(frame, () => swipe(cdp, x, y));
  if (swiped > 0) {
    return [];
  }
  const hit = await page.evaluate(
    ([px, py]) => document.elementFromPoint(px as number, py as number)?.outerHTML.slice(0, 160),
    [x, y],
  );
  return [`a finger's swipe at (${x}, ${y}) did not scroll its page; the point shows ${hit}`];
}

async function main(dir: string): Promise<number> {
  const server = serveStorybook(dir);
  const browser = await chromium.launch();
  const failed: string[] = [];
  try {
    for (const story of STORIES) {
      for (const [size, touch] of [
        ...DESKS.map((d) => [d, false] as const),
        [PHONE, true] as const,
      ]) {
        const context = await browser.newContext({
          deviceScaleFactor: 1,
          hasTouch: touch,
          isMobile: touch,
          viewport: { height: size.height, width: size.width },
        });
        const page = await context.newPage();
        await page.goto(`${server.url}iframe.html?id=${story}&viewMode=story`);
        const name = `${story} at ${size.name}`;
        const problems = await (touch ? phone(page) : desk(page)).catch((thrown: unknown) => [
          String(thrown),
        ]);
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
      `${failed.length} artifact scroll failure(s): a long artifact must scroll in the dock`,
    );
    return 1;
  }
  return 0;
}

const [dir] = process.argv.slice(2);
if (dir === undefined) {
  console.error("usage: bun scripts/artifact-scroll.ts <storybook-static-dir>");
  process.exit(2);
}
process.exit(await main(dir));
