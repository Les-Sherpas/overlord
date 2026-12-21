import { describe, expect, test as it } from "bun:test";
import { readFile } from "node:fs/promises";
import { colourLiterals } from "./colour.ts";
import { lintStatic } from "./rules.ts";
import { type Rule, STATIC_RULES } from "./types.ts";

function page(name: string): Promise<string> {
  return readFile(new URL(name, import.meta.url), "utf8");
}
describe("good", () => {
  it("option form is clean", async () => {
    expect(await lintStatic(await page("good/option-form.html"))).toEqual([]);
  });
});
describe("colourLiterals", () => {
  it("reads literals", () => {
    expect(colourLiterals("1px solid red")).toEqual(["red"]);
    expect(colourLiterals("var(--color-base-content)")).toEqual([]);
    expect(colourLiterals("var(--color-x, #fff)")).toEqual(["#fff"]);
    expect(colourLiterals("color-mix(in oklab, var(--color-primary) 20%, transparent)")).toEqual(
      [],
    );
    expect(colourLiterals("url(#a)")).toEqual([]);
  });
});
const CDN =
  '<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/daisyui.css"><link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/themes.css"><script src="https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4.2.4/dist/index.global.js"></script>';

function wrap(body: string, head = ""): string {
  return `<!doctype html><html data-theme="overlord"><head>${CDN}${head}</head><body>${body}</body></html>`;
}

describe("what the rules leave alone", () => {
  it("allows semantic classes, theme variables, anchors, icons, Tailwind's own @import and text that names a colour", async () => {
    const page = wrap(
      `<a href="#plans" class="link link-primary text-base-content/70 bg-base-100">red tape &#39;n&#39; blue</a>
       <div class="font-mono font-sans text-2xl text-[color:var(--color-primary)] rounded-box" style="border: 1px solid var(--color-base-300); background: color-mix(in oklab, var(--color-primary) 20%, transparent)">© → ✓</div>
       <svg viewBox="0 0 10 10"><path d="M0 0h10" fill="none" stroke="currentColor"/><text font-size="4">a</text></svg>`,
      '<style type="text/tailwindcss">@import "tailwindcss"; .x { color: var(--color-primary); }</style>',
    );
    expect(await lintStatic(page)).toEqual([]);
  });
});

describe("what the rules catch beyond the obvious", () => {
  const caught: [Rule, string, string][] = [
    ["colour", "a Tailwind palette class", '<p class="hover:bg-red-500">x</p>'],
    ["colour", "an arbitrary colour class", '<p class="text-[#123456]">x</p>'],
    ["colour", "a named colour in a shorthand", '<p style="border: 1px solid tomato">x</p>'],
    ["colour", "an SVG paint", '<svg><rect fill="#fff"/></svg>'],
    [
      "colour",
      "a literal in a var() fallback",
      '<p style="color: var(--color-x, rgb(1 2 3))">x</p>',
    ],
    ["colour", "a named colour as an arbitrary value", '<p class="text-[color:tomato]">x</p>'],
    ["colour", "a palette gradient stop", '<p class="from-pink-500">x</p>'],
    ["gradient", "a gradient class", '<p class="bg-linear-to-r">x</p>'],
    ["font", "the serif utility", '<p class="font-serif">x</p>'],
    ["font", "an SVG font-family", '<svg><text font-family="Arial">x</text></svg>'],
    ["size", "a size past text-2xl", '<p class="md:text-4xl">x</p>'],
    ["size", "an arbitrary size", '<p class="text-[18px]">x</p>'],
    ["size", "a font-size declaration", '<p style="font-size: 2rem">x</p>'],
    ["emoji", "an emoji as a character reference", "<p>&#x1F680;</p>"],
    ["gradient", "an SVG gradient", "<svg><linearGradient id=g></linearGradient></svg>"],
    [
      "font",
      "a font link",
      '<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter">',
    ],
    [
      "font",
      "a font import",
      '<style>@import url("https://fonts.bunny.net/css?family=inter");</style>',
    ],
    ["font", "an arbitrary font class", '<p class="font-[Inter]">x</p>'],
    ["emoji", "a flag", "<p>\u{1F1EB}\u{1F1F7}</p>"],
    ["emoji", "a text symbol made an emoji", "<p>\u26A0\uFE0F</p>"],
    [
      "whiteboard",
      "a mermaid module",
      '<script type="module">import mermaid from "https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs";</script>',
    ],
    ["whiteboard", "the opt-in attribute", "<div data-lavish-whiteboard></div>"],
    [
      "form",
      "one form without the attribute among others",
      '<form data-lavish-question="a" onsubmit="window.lavish.queuePrompt(1)"></form><form></form>',
    ],
    ["theme", "a nested theme", '<section data-theme="night">x</section>'],
  ];
  for (const [rule, what, body] of caught) {
    it(`${rule}: ${what}`, async () => {
      const found = await lintStatic(wrap(body));
      expect(found.map((f) => f.rule)).toContain(rule);
    });
  }
});

describe("bad", () => {
  for (const rule of STATIC_RULES) {
    it(`${rule} fails only ${rule}`, async () => {
      const found = await lintStatic(await page(`bad/${rule}.html`));
      expect(new Set(found.map((f) => f.rule))).toEqual(new Set([rule]));
    });
  }
  it("overflow sample is statically clean", async () => {
    expect(await lintStatic(await page("bad/overflow.html"))).toEqual([]);
  });
  it("recipes", async () => {
    const block = await readFile(
      new URL("../../packaging/lavish/design-block.md", import.meta.url),
      "utf8",
    );
    const snippets = [...block.matchAll(/```html\n(?<html>[\s\S]*?)```/gu)].map(
      (m) => m.groups?.["html"] ?? "",
    );
    expect(snippets.length).toBe(5);
    for (const s of snippets) {
      expect(await lintStatic(wrap(s))).toEqual([]);
    }
  });
});
