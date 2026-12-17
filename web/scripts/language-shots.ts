/// <reference lib="dom" />
// The DOM types: the callback of `page.evaluate` runs in the page.
/**
 * `bun scripts/language-shots.ts <storybook-static-dir> <out-dir> <en|fr> <story id>…`: each story drawn in the panel's
 * language in Chromium, saved as `<out-dir>/<id>.<language>.png`, and the words of the page that still read as English
 * (text, `aria-label`, `title`, `placeholder`) listed under the story's id. A fixture's own words (a task's title, a
 * session's summary) are data and show in the list: it is a reading aid, not a gate.
 */
import { chromium } from "playwright";
import { serveStorybook } from "./serveStorybook";

const [dir = "storybook-static", out = "/tmp", lang = "fr", ...ids] = process.argv.slice(2);
const server = serveStorybook(dir);
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { height: 900, width: 1440 } });
const ENGLISH =
  /\b(the|and|of|to|no|none|yet|open|show|shows|hide|settings|search|filter|filters|close|save|cancel|delete|remove|add|new|loading|failed|error|minutes?|hours?|days?|ago|running|waiting|ready|left|more|less|all|any|every|this|that|with|from|your|you|it|is|are|was|on|off|in|by|for|at|or|not)\b/u;
for (const id of ids) {
  await page.goto(
    `http://127.0.0.1:${server.port}/iframe.html?id=${id}&viewMode=story&globals=language:${lang}`,
  );
  await page.waitForLoadState("networkidle");
  await page.waitForTimeout(1500);
  await page.screenshot({ fullPage: false, path: `${out}/${id}.${lang}.png` });
  const texts: string[] = await page.evaluate(() => {
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const found: string[] = [];
    for (let n = walker.nextNode(); n !== null; n = walker.nextNode()) {
      const t = (n.textContent ?? "").trim();
      if (t !== "" && n.parentElement?.closest("script,style,code,pre") == null) found.push(t);
    }
    for (const el of document.querySelectorAll("[aria-label],[title],[placeholder]")) {
      for (const a of ["aria-label", "title", "placeholder"]) {
        const v = el.getAttribute(a);
        if (v) found.push(`@${a}: ${v}`);
      }
    }
    return found;
  });
  const english = [...new Set(texts.filter((t) => ENGLISH.test(t.toLowerCase())))];
  console.log(`## ${id}\n${english.map((t) => `  ${t.slice(0, 140)}`).join("\n")}`);
}
await browser.close();
server.stop();
