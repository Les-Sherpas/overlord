/**
 * The overflow rule: an artifact must not scroll sideways at 390, 900 and 1440 px. Measured in web/'s Playwright
 * chromium with the Overlord theme kit injected as the proxy injects it, and with the page's CDN snippet (Tailwind's
 * browser runtime, daisyUI) answered from the files the installed lavish packages (`dist/design/`), so the lint needs
 * no network. Any other request is refused.
 */
import { readFile } from "node:fs/promises";
import { basename, extname, join } from "node:path";
import { pathToFileURL } from "node:url";
import type { Finding } from "./types.ts";

export const WIDTHS: readonly number[] = [390, 900, 1440];
const HEIGHT = 900;
const ORIGIN = "http://artifact.test";
const PAGE_URL = `${ORIGIN}/index.html`;
const SETTLE_MS = 150;
const MAX_SETTLE_MS = 5000;

/** The CDN URLs `lavish-axi design` prints, and the file of lavish's `dist/design/` that answers each. */
export const DESIGN_FILES: Readonly<Record<string, string>> = {
  daisyui: "daisyui.css",
  daisyuiThemes: "daisyui-themes.css",
  tailwind: "tailwindcss-browser.js",
};
const CDN_URL = /^\s+(?<key>tailwind|daisyui|daisyuiThemes): "(?<url>https:[^"]+)"/gmu;
const CONTENT_TYPES: Readonly<Record<string, string>> = {
  ".css": "text/css",
  ".js": "application/javascript",
  ".woff2": "font/woff2",
};
const BODY_CLOSE = /<\/body>/iu;

/** `design`'s `cdn_urls` as `{key: url}`; throws naming the key a candidate's output lost. */
export function parseCdnUrls(designOutput: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of designOutput.matchAll(CDN_URL)) {
    found[m.groups?.["key"] ?? ""] = m.groups?.["url"] ?? "";
  }
  for (const key of Object.keys(DESIGN_FILES)) {
    if (found[key] === undefined) {
      throw new Error(`design: its cdn_urls no longer lists ${key}`);
    }
  }
  return found;
}

/** The page with the kit's stylesheet last in the body, where the proxy puts it. */
export function withTheme(html: string): string {
  const link = '<link rel="stylesheet" href="/_overlord/theme.css">';
  return BODY_CLOSE.test(html) ? html.replace(BODY_CLOSE, `${link}</body>`) : `${html}${link}`;
}

type Route = {
  abort: () => Promise<void>;
  fulfill: (response: { body: Buffer | string; contentType: string }) => Promise<void>;
  request: () => { url: () => string };
};
type Page = {
  evaluate: (script: string) => Promise<unknown>;
  goto: (url: string, options: { waitUntil: "load" }) => Promise<unknown>;
  route: (url: string, handler: (route: Route) => Promise<void>) => Promise<void>;
  setViewportSize: (size: { height: number; width: number }) => Promise<void>;
};
type Browser = { close: () => Promise<void>; newPage: () => Promise<Page> };
type Playwright = { chromium: { launch: () => Promise<Browser> } };

/** web/'s Playwright, by path: the repository's root has none of its own. */
export async function loadPlaywright(repo: string): Promise<Playwright> {
  const index = join(repo, "web/node_modules/playwright/index.mjs");
  return (await import(pathToFileURL(index).href)) as Playwright;
}

export type Assets = {
  /** Each CDN URL the page may load, and the file that answers it. */
  readonly cdn: Readonly<Record<string, string>>;
  /** The folder holding `theme.css` and its fonts, served under `/_overlord/`. */
  readonly kit: string;
};

async function answer(route: Route, html: string, assets: Assets): Promise<void> {
  const url = route.request().url();
  let file: string | undefined;
  if (url === PAGE_URL) {
    await route.fulfill({ body: withTheme(html), contentType: "text/html" });
    return;
  }
  if (url.startsWith(`${ORIGIN}/_overlord/`)) {
    file = join(assets.kit, basename(url.slice(`${ORIGIN}/_overlord/`.length)));
  } else {
    file = assets.cdn[url];
  }
  if (file === undefined) {
    await route.abort();
    return;
  }
  try {
    await route.fulfill({
      body: await readFile(file),
      contentType: CONTENT_TYPES[extname(file)] ?? "application/octet-stream",
    });
  } catch {
    await route.abort();
  }
}

/** Scrolls sideways, and by which element: the widest one not inside its own horizontal scroller. */
const MEASURE = `(() => {
  const root = document.documentElement;
  const scrolls = (el) => { for (let e = el.parentElement; e; e = e.parentElement) { const x = getComputedStyle(e).overflowX; if (x === "auto" || x === "scroll" || x === "hidden" || x === "clip") return true; } return false; };
  let culprit = "";
  let most = root.clientWidth;
  for (const el of document.body.querySelectorAll("*")) {
    const right = el.getBoundingClientRect().right;
    if (right > most + 1 && !scrolls(el)) { most = right; culprit = el.tagName.toLowerCase() + (el.className && typeof el.className === "string" ? "." + el.className.trim().split(/\\s+/).join(".") : ""); }
  }
  return { client: root.clientWidth, culprit, scroll: root.scrollWidth };
})()`;

type Measure = { readonly client: number; readonly culprit: string; readonly scroll: number };

async function settled(page: Page): Promise<Measure> {
  let last = JSON.stringify(await page.evaluate(MEASURE));
  for (let waited = 0; waited < MAX_SETTLE_MS; waited += SETTLE_MS) {
    await Bun.sleep(SETTLE_MS);
    const now = JSON.stringify(await page.evaluate(MEASURE));
    if (now === last) {
      break;
    }
    last = now;
  }
  return JSON.parse(last) as Measure;
}

/** One page's overflow findings at every width. */
async function overflowOf(browser: Browser, html: string, assets: Assets): Promise<Finding[]> {
  const page = await browser.newPage();
  await page.route("**/*", (route) => answer(route, html, assets));
  await page.setViewportSize({ height: HEIGHT, width: WIDTHS[0] ?? 390 });
  await page.goto(PAGE_URL, { waitUntil: "load" });
  await page.evaluate("document.fonts.ready.then(() => true)");
  const found: Finding[] = [];
  for (const width of WIDTHS) {
    await page.setViewportSize({ height: HEIGHT, width });
    const m = await settled(page);
    if (m.scroll > m.client + 1) {
      const who = m.culprit === "" ? "" : `, widest: ${m.culprit}`;
      found.push({
        detail: `at ${width}px: scrollWidth ${m.scroll} > ${m.client}${who}`,
        rule: "overflow",
      });
    }
  }
  return found;
}

/** The overflow findings of each page, by name, in one browser. */
export async function measureOverflow(
  pages: ReadonlyMap<string, string>,
  assets: Assets,
  repo: string,
): Promise<Map<string, Finding[]>> {
  const { chromium } = await loadPlaywright(repo);
  const browser = await chromium.launch();
  try {
    const out = new Map<string, Finding[]>();
    for (const [name, html] of pages) {
      out.set(name, await overflowOf(browser, html, assets));
    }
    return out;
  } finally {
    await browser.close();
  }
}
