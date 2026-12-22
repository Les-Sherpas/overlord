/// <reference lib="dom" />
// The DOM types: `measure`'s callback runs in the page.
/**
 * `bun scripts/chat-room.ts <storybook-static-dir>`: DESIGN.md's rule one, measured in Chromium. The main session's
 * chat is never covered: with every pending item, banner and pop-up at once (`Features/Shell/Home`'s
 * `*EverythingAtOnce` stories), at two phone and two desk sizes, the thread keeps at least MIN_LOG_SHARE of the window's
 * height and MIN_LOG_WIDTH px of width, nothing else is drawn on its centre, nothing but the queue sits between it and
 * the message box, and the message box stays inside the window, uncovered, and takes the focus. What waits is behind the head's
 * Questions button, one tap to open the dock's Questions tab (beside the chat at the desk, measured again there) and one
 * back to the whole chat, which gets its width back. On a phone, with an iOS keyboard up, Send
 * stays above it, uncovered, with no tab bar, and one tap sends.
 * A touch device with a wide screen also keeps the model glyph in a 320px composer column.
 * Exits non-zero naming every case and measure that failed.
 */
import { join } from "node:path";
import process from "node:process";
import { chromium, type Locator, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

/**
 * The thread's least share of the window's height: 40% is 296px at 360×740, about eleven lines of the chat's 16px text
 * on a 26px line, room to read a reply whole; below it the composer and what waits over it own the screen.
 */
const MIN_LOG_SHARE = 0.4;
/** The thread's least width: a 320px column still holds a line of about 35 characters of the chat's text. */
const MIN_LOG_WIDTH = 320;

type Size = { readonly name: string; readonly width: number; readonly height: number };
const PHONES: readonly Size[] = [
  { height: 844, name: "390×844", width: 390 },
  { height: 740, name: "360×740", width: 360 },
];
const DESKS: readonly Size[] = [
  { height: 900, name: "1440×900", width: 1440 },
  { height: 768, name: "1024×768", width: 1024 },
];

type Case = { readonly story: string; readonly sizes: readonly Size[]; readonly touch: boolean };

/** An iOS keyboard's height at a phone's width (the iPhone's 336px with its bar, a little less on a narrower screen). */
const KEYBOARD_PX = 336;

/**
 * Before the page loads, on a phone: a visual viewport the check moves as iOS Safari does when its keyboard opens. The
 * layout keeps its full height and only the visible part shrinks, which no desktop browser does by itself.
 */
const FAKE_IOS_VIEWPORT = `(() => {
  let keyboard = 0;
  const view = new EventTarget();
  Object.defineProperties(view, {
    height: { get: () => innerHeight - keyboard },
    offsetLeft: { value: 0 },
    offsetTop: { value: 0 },
    pageLeft: { value: 0 },
    pageTop: { value: 0 },
    scale: { value: 1 },
    width: { get: () => innerWidth },
  });
  Object.defineProperty(window, "visualViewport", { configurable: true, value: view });
  window.__keyboard = (px) => {
    keyboard = px;
    view.dispatchEvent(new Event("resize"));
  };
})();`;

/**
 * With an iOS keyboard up: Send sits wholly in what the screen still shows, nothing covers it, no tab bar shows, and one
 * tap on it sends the message, the box keeping its focus.
 */
async function keyboardUp(page: Page): Promise<string[]> {
  const box = page.locator("[data-composer] textarea");
  await box.tap();
  const draft = "Send from the phone with the keyboard open.";
  await box.fill(draft);
  // `__keyboard` is FAKE_IOS_VIEWPORT's, in the page: an expression, so no type is claimed for it here.
  await page.evaluate(`window.__keyboard(${KEYBOARD_PX})`);
  await page.waitForTimeout(300);
  const send = page.locator("[data-composer]").getByRole("button", { name: "Send" });
  const seen = await page.evaluate(() => {
    const view = window.visualViewport;
    const button = [...document.querySelectorAll<HTMLButtonElement>("[data-composer] button")].find(
      (b) => b.getAttribute("aria-label") === "Send" || b.textContent?.trim() === "Send",
    );
    const tabs = document.querySelector<HTMLElement>('nav[aria-label="Sections"]');
    if (button === undefined || view === null) {
      return { covered: "no Send button", inside: false, tabs: false };
    }
    const r = button.getBoundingClientRect();
    const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return {
      covered: hit !== null && button.contains(hit) ? null : `${hit?.tagName ?? "nothing"}`,
      inside: r.top >= view.offsetTop && r.bottom <= view.offsetTop + view.height,
      tabs: tabs?.checkVisibility() === true,
    };
  });
  const out: string[] = [];
  if (!seen.inside) {
    out.push("with the keyboard up, Send is not wholly above the keyboard");
  }
  if (seen.covered !== null) {
    out.push(`with the keyboard up, Send is covered by ${seen.covered}`);
  }
  if (seen.tabs) {
    out.push("with the keyboard up, the tab bar shows");
  }
  if (out.length === 0) {
    await send.tap();
    const focused = await box.evaluate((el) => document.activeElement === el);
    if (!focused) {
      out.push("tapping Send took the focus from the message box");
    }
    const sent = page.getByRole("log").locator('[data-sent="sent"]').getByText(draft, {
      exact: true,
    });
    try {
      await sent.waitFor({ timeout: 5_000 });
    } catch (error) {
      out.push(`one tap did not send the typed message to the conversation: ${String(error)}`);
    }
  }
  return out;
}

/** What `*EverythingAtOnce` has waiting as questions: two asks and two approvals (the stalled sessions are not questions). */
const QUESTIONS_WAITING = 4;

const CASES: readonly Case[] = [
  {
    sizes: PHONES,
    story: "pages-chat-sessionchat--home-on-a-phone-everything-at-once",
    touch: true,
  },
  {
    sizes: DESKS,
    story: "pages-chat-sessionchat--home-at-the-desk-everything-at-once",
    touch: false,
  },
];

/** What the page measures of the thread and the message box, in CSS pixels. */
type Room = {
  readonly logHeight: number;
  readonly logWidth: number;
  readonly logCovered: string | null;
  readonly boxInside: boolean;
  readonly boxCovered: string | null;
  readonly boxFocused: boolean;
  /** What is drawn between the thread and the message box other than the queue, named; null when nothing is. */
  readonly between: string | null;
};

async function measure(page: Page): Promise<Room> {
  return await page.evaluate(() => {
    const log = document.querySelector<HTMLElement>('[role="log"]');
    const composer = document.querySelector<HTMLElement>("[data-composer]");
    const box = composer?.querySelector<HTMLTextAreaElement>("textarea") ?? null;
    if (log === null || composer === null || box === null) {
      throw new Error(
        "no thread (role=log) or no message box ([data-composer] textarea) on the page",
      );
    }
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const r = log.getBoundingClientRect();
    const top = Math.max(r.top, 0);
    const bottom = Math.min(r.bottom, vh);
    const left = Math.max(r.left, 0);
    const right = Math.min(r.right, vw);
    const named = (hit: Element) => `${hit.tagName.toLowerCase()}.${hit.className}`.slice(0, 120);
    /** What is drawn at (x, y), when it is not inside `owner`: its tag and classes, to name the culprit. */
    const coveredAt = (owner: HTMLElement, x: number, y: number): string | null => {
      const hit = document.elementFromPoint(x, y);
      if (hit !== null && owner.contains(hit)) {
        return null;
      }
      return hit === null ? "nothing" : named(hit);
    };
    const b = box.getBoundingClientRect();
    const c = composer.getBoundingClientRect();
    // Down the gap from the thread's foot to the composer's head, every 4px across the box's column: each point is the
    // queue's or a frame holding the composer (the column, the page), never anything else.
    let between: string | null = null;
    for (let y = Math.ceil(r.bottom) + 1; y < Math.floor(c.top) && between === null; y += 4) {
      for (let x = Math.ceil(c.left) + 1; x < Math.floor(c.right) && between === null; x += 4) {
        const hit = document.elementFromPoint(x, y);
        if (
          hit !== null &&
          hit.closest('[data-slot="chat-queue"]') === null &&
          !hit.contains(composer)
        ) {
          between = named(hit);
        }
      }
    }
    const room = {
      between,
      boxCovered: coveredAt(composer, b.left + b.width / 2, b.top + b.height / 2),
      boxInside: b.top >= 0 && b.bottom <= vh && b.left >= 0 && b.right <= vw && b.height > 0,
      logCovered:
        bottom > top ? coveredAt(log, (left + right) / 2, (top + bottom) / 2) : "not on screen",
      logHeight: Math.max(0, bottom - top),
      logWidth: Math.max(0, right - left),
    };
    // Measured before the focus: on a phone a focused box stands the tab bar down, which moves the page under it.
    box.focus();
    return { ...room, boxFocused: document.activeElement === box };
  });
}

/** Every rule-one failure of `room` in a window `size`, as lines naming the measure. */
function failuresOf(room: Room, size: Size): string[] {
  const out: string[] = [];
  const least = Math.round(size.height * MIN_LOG_SHARE);
  if (room.logHeight < least) {
    out.push(`the thread is ${Math.round(room.logHeight)}px tall, under ${least}px`);
  }
  if (room.logWidth < MIN_LOG_WIDTH) {
    out.push(`the thread is ${Math.round(room.logWidth)}px wide, under ${MIN_LOG_WIDTH}px`);
  }
  if (room.logCovered !== null) {
    out.push(`the thread's centre is covered by ${room.logCovered}`);
  }
  if (!room.boxInside) {
    out.push("the message box is not wholly inside the window");
  }
  if (room.boxCovered !== null) {
    out.push(`the message box is covered by ${room.boxCovered}`);
  }
  if (room.between !== null) {
    out.push(
      `${room.between} sits between the thread and the message box, where only the queue may`,
    );
  }
  if (!room.boxFocused) {
    out.push("the message box does not take the focus");
  }
  return out;
}

/**
 * What waits on the owner is behind the head's Questions button: one tap opens the dock's Questions tab (a column beside
 * the chat at the desk, the dock's sheet on a phone), whose list names every ask and approval waiting; an approval is
 * answered from its reader (Approve in the pinned action bar), reached by opening its row. At the desk the dock is a
 * column beside the chat, so rule one is measured again with the tab open; a phone's sheet is the rule's one exception.
 * One tap closes the tab: Escape on the list at the desk, the sheet's Close on a phone. The button reads the count of
 * everything pending. Returns every failure, as lines.
 */
async function questionsHoldWhatWaits(page: Page, touch: boolean, size: Size): Promise<string[]> {
  // A finger taps (a mouse click would blur the box mid-press on a phone, as no finger does: `steadyTaps`).
  const press = (target: Locator) => (touch ? target.tap() : target.click());
  const button = page.getByRole("button", { name: /waiting on you$/u });
  if (!(await button.isVisible())) {
    return ["the head shows no Questions button"];
  }
  await press(button);
  const tab = page.getByRole("tabpanel", { name: "Questions" });
  await tab.waitFor({ state: "visible", timeout: 5_000 });
  const out: string[] = [];
  if (!touch) {
    // Let the dock's at-rest reflow (the sidebar folding at 1024) settle before measuring.
    await page.waitForTimeout(400);
    out.push(
      ...failuresOf(await measure(page), size).map((p) => `with the Questions tab open: ${p}`),
    );
    // `measure` focuses the message box, a field, where the dock's keys never act; the list's Escape needs it left.
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  }
  const rows = tab.getByRole("listitem");
  const waiting = await rows.count();
  if (waiting < QUESTIONS_WAITING) {
    return [...out, `the Questions list names ${waiting} items, fewer than ${QUESTIONS_WAITING}`];
  }
  // Approvals answer only in their reader: open the rows in turn until one shows Approve, coming back each time.
  const approve = tab.getByRole("button", { name: /^Approve/u });
  // The reader is the first region; an approval's reader holds its own ("Exact call") inside it.
  const reader = tab.getByRole("region").first();
  const back = tab.getByRole("button", { name: /^(‹|Back)/u });
  let answerable = false;
  try {
    for (let row = 0; row < waiting && !answerable; row += 1) {
      await press(rows.nth(row).getByRole("button").first());
      await reader.waitFor({ state: "visible", timeout: 5_000 });
      answerable = (await approve.count()) > 0;
      await press(back);
      await rows.first().waitFor({ state: "visible", timeout: 5_000 });
    }
  } catch (thrown: unknown) {
    // Reported, and the tab is still closed below: a sheet left open would cover the next steps' message box.
    out.push(`reading the Questions rows: ${String(thrown)}`);
  }
  if (!answerable) {
    out.push("no row of the Questions list opens to an Approve button");
  }
  if (touch) {
    await press(page.getByRole("button", { name: "Close", exact: true }));
  } else {
    await page.keyboard.press("Escape");
  }
  await tab.waitFor({ state: "detached", timeout: 5_000 });
  // The phone's sheet leaves with its exit animation: the composer is tapped only once it is gone.
  await page
    .locator('[data-slot="sheet-portal"]')
    .waitFor({ state: "detached", timeout: 5_000 })
    .catch(() => out.push("the dock sheet is still drawn after the Questions tab closed"));
  if ((await page.getByRole("dialog").count()) > 0) {
    out.push("a dialog is still open after the Questions tab closed");
  }
  return out;
}

/**
 * A spin-off floating over the thread (desk only: the button hides on a phone) obeys rule one as everything else: select
 * a message's words, press Spin-off, and the thread, its centre and the message box are measured again.
 */
async function spinoffHoldsRoom(page: Page): Promise<string[]> {
  const picked = await page.evaluate(() => {
    // The last message's words: the thread rests at its end, so they are in view.
    const texts = document.querySelectorAll<HTMLElement>('[role="log"] [data-cite-text]');
    const text = texts[texts.length - 1];
    const words = text?.ownerDocument.createTreeWalker(text, NodeFilter.SHOW_TEXT).nextNode();
    if (text === undefined || words === null || words === undefined) {
      return false;
    }
    text.scrollIntoView({ block: "center" });
    const range = document.createRange();
    range.setStart(words, 0);
    range.setEnd(words, Math.min(5, words.textContent?.length ?? 0));
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    return true;
  });
  if (!picked) {
    return ["no message text in the thread to select"];
  }
  const button = page.getByRole("button", { name: "Spin-off", exact: true });
  await button.waitFor({ state: "visible", timeout: 5_000 });
  await button.click();
  await page.getByRole("region", { name: "Spin-off" }).waitFor({ timeout: 5_000 });
  const size = page.viewportSize() ?? { height: 900, width: 1440 };
  const out = failuresOf(await measure(page), { height: size.height, name: "", width: size.width });
  const window = await page.getByRole("region", { name: "Spin-off" }).boundingBox();
  const composer = await page.locator("[data-composer]").boundingBox();
  if (window !== null && composer !== null && window.y + window.height > composer.y) {
    out.push("the spin-off window reaches the composer");
  }
  await page.getByRole("button", { name: /^Close the spin-off/u }).click();
  await page
    .getByRole("region", { name: "Spin-off" })
    .waitFor({ state: "detached", timeout: 5_000 });
  return out;
}

/** What is measured last in a window: the spin-off over the thread at a desk, the iOS keyboard on a phone. */
async function afterwards(page: Page, touch: boolean): Promise<string[]> {
  if (touch) {
    return await keyboardUp(page);
  }
  return (await spinoffHoldsRoom(page)).map((p) => `with a spin-off open: ${p}`);
}

async function checkNarrowTouchModelChip(page: Page, url: string): Promise<void> {
  const name = "320px model chip on a wide touch viewport";
  await page.goto(`${url}iframe.html?id=organisms-chat-modelchip--narrow&viewMode=story`);
  if (!(await page.evaluate(() => matchMedia("(pointer: coarse)").matches))) {
    throw new Error(`${name}: browser did not emulate a coarse pointer`);
  }
  const glyph = page
    .getByRole("button", { name: /Change model and thinking/u })
    .locator("svg.lucide-cpu");
  await glyph.waitFor({ state: "visible", timeout: 5000 });
  console.log(`ok   ${name}`);
}

async function main(dir: string): Promise<number> {
  const server = serveStorybook(dir);
  const browser = await chromium.launch();
  const failed: string[] = [];
  try {
    const touchPage = await browser.newPage({
      hasTouch: true,
      isMobile: true,
      viewport: { height: 900, width: 1024 },
    });
    try {
      await checkNarrowTouchModelChip(touchPage, server.url);
    } finally {
      await touchPage.close();
    }
    for (const { story, sizes, touch } of CASES) {
      for (const size of sizes) {
        const context = await browser.newContext({
          deviceScaleFactor: 1,
          hasTouch: touch,
          isMobile: touch,
          viewport: { height: size.height, width: size.width },
        });
        const page = await context.newPage();
        if (touch) {
          await page.addInitScript(FAKE_IOS_VIEWPORT);
        }
        await page.goto(`${server.url}iframe.html?id=${story}&viewMode=story`);
        await page.locator('[role="log"]').waitFor({ timeout: 20_000 });
        await page.locator("[data-composer] textarea").waitFor({ timeout: 20_000 });
        const name = `${story} at ${size.name}`;
        const before = await measure(page);
        const problems = failuresOf(before, size);
        const brief = await questionsHoldWhatWaits(page, touch, size).catch((thrown: unknown) => [
          String(thrown),
        ]);
        if (brief.length > 0) {
          problems.push(...brief);
          const shot = process.env.CHAT_ROOM_SHOTS;
          if (shot !== undefined) {
            await page.screenshot({ path: join(shot, `${story}-${size.name}.png`) });
          }
        }
        const after = await measure(page);
        problems.push(
          ...failuresOf(after, size).map((p) => `after the Questions list was read: ${p}`),
        );
        problems.push(...(await afterwards(page, touch)));
        console.log(
          `${problems.length === 0 ? "ok  " : "FAIL"} ${name}: thread ${Math.round(before.logHeight)}×${Math.round(before.logWidth)}px`,
        );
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
      `${failed.length} rule-one failure(s): DESIGN.md "Rule one: the main session's chat is never covered"`,
    );
    return 1;
  }
  return 0;
}

const [dir] = process.argv.slice(2);
if (dir === undefined) {
  console.error("usage: bun scripts/chat-room.ts <storybook-static-dir>");
  process.exit(2);
}
process.exit(await main(dir));
