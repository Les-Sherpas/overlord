/// <reference lib="dom" />
// The DOM types: `measure`'s callback runs in the page.
/**
 * `bun scripts/chat-room.ts <storybook-static-dir>`: DESIGN.md's rule one, measured in Chromium. The main session's
 * chat is never covered: with every pending item, banner and pop-up at once (`Features/Shell/Home`'s
 * `*EverythingAtOnce` stories), at two phone and two desk sizes, the thread keeps at least MIN_LOG_SHARE of the window's
 * height and MIN_LOG_WIDTH px of width, nothing else is drawn on its centre, and the message box stays inside the
 * window, uncovered, and takes the focus. The pending bar opens on a tap and one more tap gives the whole chat back. On a
 * phone, with an iOS keyboard up, Send stays above it, uncovered, with no tab bar, and one tap sends.
 * Exits non-zero naming every case and measure that failed.
 */
import { join, normalize } from "node:path";
import process from "node:process";
import { chromium, type Page } from "playwright";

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
    offsetTop: { value: 0 },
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
  await box.fill("Ship it");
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
  }
  return out;
}
const CASES: readonly Case[] = [
  { sizes: PHONES, story: "features-shell-home--on-a-phone-everything-at-once", touch: true },
  { sizes: DESKS, story: "features-shell-home--at-the-desk-everything-at-once", touch: false },
];

/** What the page measures of the thread and the message box, in CSS pixels. */
type Room = {
  readonly logHeight: number;
  readonly logWidth: number;
  readonly logCovered: string | null;
  readonly boxInside: boolean;
  readonly boxCovered: string | null;
  readonly boxFocused: boolean;
  /** Whether a pending list (the bar's items) is drawn over the message box, overflowing its region onto it. */
  readonly listOverBox: boolean;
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
    /** What is drawn at (x, y), when it is not inside `owner`: its tag and classes, to name the culprit. */
    const coveredAt = (owner: HTMLElement, x: number, y: number): string | null => {
      const hit = document.elementFromPoint(x, y);
      if (hit !== null && owner.contains(hit)) {
        return null;
      }
      return hit === null
        ? "nothing"
        : `${hit.tagName.toLowerCase()}.${hit.className}`.slice(0, 120);
    };
    const b = box.getBoundingClientRect();
    const c = composer.getBoundingClientRect();
    const listOverBox = [
      ...document.querySelectorAll<HTMLElement>('[data-slot="pending-list"]'),
    ].some((list) => {
      const l = list.getBoundingClientRect();
      return list.checkVisibility() && l.height > 0 && l.bottom > c.top && l.top < c.bottom;
    });
    const room = {
      listOverBox,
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
  if (room.listOverBox) {
    out.push("the pending bar's items are drawn over the message box");
  }
  if (!room.boxFocused) {
    out.push("the message box does not take the focus");
  }
  return out;
}

/**
 * With the message box focused, as while typing: opens the pending bar, then closes what it opened in one tap (the bar
 * again at the desk, the sheet's Close on a phone). At the desk the thread is held to rule one with the items open too.
 * Then opens the long ask's form from the items and closes it: that one tap leaves nothing open over the chat.
 */
async function openAndClose(page: Page, touch: boolean, size: Size): Promise<string | null> {
  const bar = page.locator('[data-slot="pending-bar"]');
  if ((await bar.count()) === 0) {
    return "no pending bar, though items wait";
  }
  // A finger taps (a mouse click would blur the box mid-press on a phone, as no finger does: `steadyTaps`).
  const press = (target: ReturnType<Page["locator"]>) => (touch ? target.tap() : target.click());
  await press(bar);
  const list = page.locator('[data-slot="pending-list"]');
  await list.first().waitFor({ state: "visible", timeout: 5_000 });
  // At the desk what the bar opens sits in the flow, under it: the thread keeps its room even then.
  if (!touch) {
    const opened = await measure(page);
    console.log(
      `     with its items open: thread ${Math.round(opened.logHeight)}×${Math.round(opened.logWidth)}px`,
    );
    const open = failuresOf(opened, size).map((p) => `with its items open: ${p}`);
    if (open.length > 0) {
      return open.join("; ");
    }
  }
  await press(touch ? page.getByRole("dialog").getByRole("button", { name: "Close" }) : bar);
  await list.first().waitFor({ state: "hidden", timeout: 5_000 });
  // The long ask's form, opened from the bar's items: closing it is one tap back to the whole chat, never to the bar's.
  await press(bar);
  await list.first().waitFor({ state: "visible", timeout: 5_000 });
  await press(list.getByRole("button", { name: "Answer Lead" }).first());
  const form = page.getByRole("dialog", { name: /How should the release go out/u });
  await form.waitFor({ state: "visible", timeout: 5_000 });
  await press(form.getByRole("button", { name: "Close" }).first());
  await form.waitFor({ state: "detached", timeout: 5_000 });
  await list.first().waitFor({ state: "hidden", timeout: 5_000 });
  if ((await page.getByRole("dialog").count()) > 0) {
    return "a dialog is still open after the ask's form closed";
  }
  return null;
}

/** Serves `dir` (a static Storybook) on a free port of 127.0.0.1. */
function serve(dir: string) {
  return Bun.serve({
    fetch: (request) => {
      const path = normalize(decodeURIComponent(new URL(request.url).pathname)).replace(
        /^\/+/u,
        "",
      );
      if (path.startsWith("..")) {
        return new Response("outside the build", { status: 403 });
      }
      const file = Bun.file(join(dir, path === "" ? "index.html" : path));
      // A story's live calls (the change stream) are not in the build: a 404, as overlordd unreachable answers them.
      return file.size === 0
        ? new Response("not in the build", { status: 404 })
        : new Response(file);
    },
    hostname: "127.0.0.1",
    port: 0,
  });
}

async function main(dir: string): Promise<number> {
  const server = serve(dir);
  const browser = await chromium.launch();
  const failed: string[] = [];
  try {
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
        await page.locator('[data-slot="pending-bar"]').waitFor({ timeout: 20_000 });
        const name = `${story} at ${size.name}`;
        const before = await measure(page);
        const problems = failuresOf(before, size);
        const toggle = await openAndClose(page, touch, size).catch((thrown: unknown) =>
          String(thrown),
        );
        if (toggle !== null) {
          problems.push(toggle);
          const shot = process.env["CHAT_ROOM_SHOTS"];
          if (shot !== undefined) {
            await page.screenshot({ path: join(shot, `${story}-${size.name}.png`) });
          }
        }
        const after = await measure(page);
        problems.push(...failuresOf(after, size).map((p) => `after one tap closed it: ${p}`));
        if (touch) {
          problems.push(...(await keyboardUp(page)));
        }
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
