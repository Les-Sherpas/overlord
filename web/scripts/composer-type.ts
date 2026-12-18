/// <reference lib="dom" />
// The DOM types: `measure`'s callback runs in the page.
/**
 * `bun scripts/composer-type.ts <storybook-static-dir>`: the composer's text is the chat's text, measured in Chromium.
 * On the home story at a phone (390×844, touch) and two desk widths, for every Reading size and face, the message box's
 * computed font size, line height and `font-size-adjust` equal a reply's in the thread, and the reply's size is the
 * Reading step's design size times the type scale. At every interface text size too: the reply keeps that size (the
 * interface size never scales the chat), while the page title is its M size times the step's
 * `UI_TEXT_SCALES`. Exits non-zero naming every case that differs.
 */
import process from "node:process";
import { READING_FONTS, READING_SIZES, UI_TEXT_SCALES } from "@overlord/core/reading/reading";
import { TYPE_SCALE } from "@overlord/core/tokens/typography";
import { chromium, type Page } from "playwright";
import { serveStorybook } from "./serveStorybook";

/** Each Reading size's design chat size in px, before the type scale: `index.css`'s `--chat-size` steps. */
const DESIGN_CHAT_PX: Record<(typeof READING_SIZES)[number], number> = {
  l: 18 / 1.2,
  m: 16 / 1.2,
  s: 15 / 1.2,
  xl: 20 / 1.2,
  xs: 14 / 1.2,
};

type Screen = {
  readonly name: string;
  readonly story: string;
  readonly width: number;
  readonly height: number;
  readonly touch: boolean;
};
const SCREENS: readonly Screen[] = [
  {
    height: 844,
    name: "phone 390×844",
    story: "pages-chat-sessionchat--home-on-a-phone-everything-at-once",
    touch: true,
    width: 390,
  },
  {
    height: 768,
    name: "desk 1024×768",
    story: "pages-chat-sessionchat--home-at-the-desk-everything-at-once",
    touch: false,
    width: 1024,
  },
  {
    height: 900,
    name: "desk 1440×900",
    story: "pages-chat-sessionchat--home-at-the-desk-everything-at-once",
    touch: false,
    width: 1440,
  },
];

/** The type a box draws its text in, as computed. */
type Type = { readonly size: number; readonly lineHeight: string; readonly adjust: string };
type Measure = { readonly chat: Type; readonly composer: Type; readonly ui: number };

/** An interface text the interface size scales and the chat size does not: the page title in the header. */
const UI_TEXT = '[data-slot="page-title"] h1';

/** What differs between the composer and the chat in one case, and whether the chat sits at its scaled step. */
function failuresOf(m: Measure, expectedPx: number): string[] {
  const out: string[] = [];
  if (Math.abs(m.composer.size - m.chat.size) > 0.01) {
    out.push(
      `composer ${m.composer.size}px, chat ${m.chat.size}px: the composer must read --chat-text`,
    );
  }
  if (m.composer.lineHeight !== m.chat.lineHeight) {
    out.push(`composer line height ${m.composer.lineHeight}, chat ${m.chat.lineHeight}`);
  }
  if (m.composer.adjust !== m.chat.adjust) {
    out.push(
      `composer font-size-adjust ${m.composer.adjust}, chat ${m.chat.adjust}: the composer must draw at the chat's x-height`,
    );
  }
  if (Math.abs(m.chat.size - expectedPx) > 0.01) {
    out.push(
      `chat ${m.chat.size}px, expected ${expectedPx.toFixed(3)}px (the step's design size × ${TYPE_SCALE})`,
    );
  }
  return out;
}

type Size = (typeof READING_SIZES)[number];
type Font = (typeof READING_FONTS)[number];

/** The reply's, the message box's and the page title's type once the root draws these Reading choices. */
async function measure(page: Page, size: Size, font: Font, ui: Size): Promise<Measure> {
  return await page.evaluate(
    ({ size, font, ui, uiText }) => {
      const root = document.documentElement;
      root.dataset.readingSize = size;
      root.dataset.readingFont = font;
      root.dataset.readingUi = ui;
      const typeOf = (el: Element): Type => {
        const style = getComputedStyle(el);
        return {
          adjust: style.fontSizeAdjust,
          lineHeight: style.lineHeight,
          size: Number.parseFloat(style.fontSize),
        };
      };
      const chat = document.querySelector('[role="log"] [data-reply]');
      const composer = document.querySelector("[data-composer] textarea");
      const interfaceText = document.querySelector(uiText);
      if (chat === null || composer === null || interfaceText === null) {
        throw new Error(
          `no reply ([data-reply]), no message box or no page title (${uiText}) on the page`,
        );
      }
      return { chat: typeOf(chat), composer: typeOf(composer), ui: typeOf(interfaceText).size };
    },
    { font, size, ui, uiText: UI_TEXT },
  );
}

/** Every case on one screen, interface size M first: the page title's M size is what the others multiply. */
async function screenFailures(
  page: Page,
  screen: Screen,
): Promise<{ cases: number; failed: string[] }> {
  const failed: string[] = [];
  let cases = 0;
  let uiAtM: number | undefined;
  for (const ui of ["m", ...READING_SIZES.filter((s) => s !== "m")] as const) {
    for (const size of READING_SIZES) {
      for (const font of READING_FONTS) {
        const measured = await measure(page, size, font, ui);
        cases += 1;
        uiAtM ??= measured.ui;
        const problems = failuresOf(measured, DESIGN_CHAT_PX[size] * TYPE_SCALE);
        const expectedUiPx = uiAtM * UI_TEXT_SCALES[ui];
        if (Math.abs(measured.ui - expectedUiPx) > 0.01) {
          problems.push(
            `page title ${measured.ui}px, expected ${expectedUiPx.toFixed(3)}px (its M size × ${UI_TEXT_SCALES[ui]})`,
          );
        }
        failed.push(
          ...problems.map(
            (p) => `${screen.name}, size ${size}, face ${font}, interface ${ui}: ${p}`,
          ),
        );
      }
    }
  }
  return { cases, failed };
}

async function main(dir: string): Promise<number> {
  const server = serveStorybook(dir);
  const browser = await chromium.launch();
  const failed: string[] = [];
  let cases = 0;
  try {
    for (const screen of SCREENS) {
      const context = await browser.newContext({
        deviceScaleFactor: 1,
        hasTouch: screen.touch,
        isMobile: screen.touch,
        viewport: { height: screen.height, width: screen.width },
      });
      const page = await context.newPage();
      await page.goto(`${server.url}iframe.html?id=${screen.story}&viewMode=story`);
      await page.locator('[role="log"] [data-reply]').first().waitFor({ timeout: 20_000 });
      await page.locator("[data-composer] textarea").waitFor({ timeout: 20_000 });
      const result = await screenFailures(page, screen);
      cases += result.cases;
      failed.push(...result.failed);
      await context.close();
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
      `${failed.length} difference(s): DESIGN.md "The composer is set at the chat's size"`,
    );
    return 1;
  }
  console.log(
    `ok   composer type = chat type, unmoved by the interface text size, in ${cases} cases`,
  );
  return 0;
}

const [dir] = process.argv.slice(2);
if (dir === undefined) {
  console.error("usage: bun scripts/composer-type.ts <storybook-static-dir>");
  process.exit(2);
}
process.exit(await main(dir));
