/**
 * The static half of the design lint: what `packaging/lavish/design-block.md` forbids, read off an artifact's HTML
 * (`scan.ts`; no browser). One rule per sentence of the block; a finding names its rule, and `bad/<rule>.html` is the
 * page that fails that rule alone. The overflow rule needs a browser: `overflow.ts`.
 */

import { colourFindings } from "./colour.ts";
import { classTokens, cssTexts, declarations, type Scan, scan } from "./scan.ts";
import type { Finding, Rule } from "./types.ts";

const FONT_FACE = /@font-face\b/iu;
const IMPORT = /@import\s+(?:url\(\s*)?["']?(?<target>[^"')\s;]+)/giu;
/** A font service or a font file: the hosts that serve fonts, a font file extension, a `family=` query. */
const FONT_RESOURCE =
  /fonts\.(?:googleapis|gstatic|bunny)\.|fontshare|typekit|fontawesome|\.(?:woff2?|ttf|otf|eot)(?:[?#]|$)|[?&]family=/iu;
const ARBITRARY_FONT = /^(?:[^:\s]+:)*font-\[/u;
/** `font-sans` and `font-mono` are the theme's Geist and Geist Mono; `font-serif` is neither. */
const SERIF_FONT = /^(?:[^:\s]+:)*font-serif$/u;
/** A text size past `text-2xl`, or an arbitrary one (`text-[18px]`, `text-[length:2rem]`, `text-[clamp(…)]`). */
const SIZE_UTILITY =
  /^(?:[^:\s]+:)*text-(?:[3-9]xl|\[(?:length:)?(?:[\d.]|(?:calc|clamp|min|max)\())/u;
/** lavish's CDN snippet: the Tailwind browser runtime, daisyUI and daisyUI's themes. */
const CDN_PARTS: readonly (readonly [string, string, RegExp])[] = [
  ["script", "src", /\/@tailwindcss\/browser@[^/]+\//u],
  ["link", "href", /\/daisyui@[^/]+\/daisyui\.css$/u],
  ["link", "href", /\/daisyui@[^/]+\/themes\.css$/u],
];
const NUMERIC_ENTITY = /&#(?:x(?<hex>[0-9a-f]+)|(?<dec>\d+));/giu;
const GRADIENT = /(?:repeating-)?(?:linear|radial|conic)-gradient\(/iu;
const GRADIENT_UTILITY =
  /^(?:[^:\s]+:)*bg-(?:gradient-to-[a-z]+|linear-\S+|radial(?:-\S+)?|conic(?:-\S+)?)$/u;
const QUEUE_PROMPT = /queuePrompt/u;
const MERMAID = /mermaid/iu;
const WHITESPACE = /\s+/u;
const EMOJI =
  /\p{Emoji_Presentation}|\p{Extended_Pictographic}\uFE0F|\p{Regional_Indicator}|[0-9#*]\uFE0F?\u20E3/u;

function finding(rule: Rule, detail: string): Finding {
  return { detail, rule };
}

function fontCssFindings(css: string): Finding[] {
  const found = declarations(css)
    .filter(({ property }) => property === "font-family")
    .map(() => finding("font", "font-family"));
  if (FONT_FACE.test(css)) {
    found.push(finding("font", "@font-face"));
  }
  for (const m of css.matchAll(IMPORT)) {
    const target = m.groups?.["target"] ?? "";
    if (FONT_RESOURCE.test(target)) {
      found.push(finding("font", `@import ${target}`));
    }
  }
  return found;
}

function fontFindings(page: Scan): Finding[] {
  const found = cssTexts(page).flatMap(fontCssFindings);
  for (const { tag, name, value } of page.attributes) {
    if (tag === "link" && name === "href" && FONT_RESOURCE.test(value)) {
      found.push(finding("font", `<link href="${value}">`));
    }
    if (tag === "link" && name === "as" && value.toLowerCase() === "font") {
      found.push(finding("font", '<link as="font">'));
    }
  }
  for (const { tag, name } of page.attributes) {
    if (name === "font-family") {
      found.push(finding("font", `font-family on <${tag}>`));
    }
  }
  for (const token of classTokens(page)) {
    if (ARBITRARY_FONT.test(token) || SERIF_FONT.test(token)) {
      found.push(finding("font", `class ${token}`));
    }
  }
  return found;
}

function sizeFindings(page: Scan): Finding[] {
  const found = cssTexts(page)
    .flatMap(declarations)
    .filter(({ property }) => property === "font-size")
    .map(({ value }) => finding("size", `font-size: ${value.trim()}`));
  for (const token of classTokens(page)) {
    if (SIZE_UTILITY.test(token)) {
      found.push(finding("size", `class ${token}`));
    }
  }
  return found;
}

function cdnFindings(page: Scan): Finding[] {
  return CDN_PARTS.filter(
    ([tag, name, url]) =>
      !page.attributes.some((a) => a.tag === tag && a.name === name && url.test(a.value)),
  ).map(([tag, , url]) =>
    finding("cdn", `no <${tag}> of lavish's CDN snippet matching ${url.source}`),
  );
}

function gradientFindings(page: Scan): Finding[] {
  const found = cssTexts(page)
    .filter((css) => GRADIENT.test(css))
    .map(() => finding("gradient", "a CSS gradient"));
  for (const token of classTokens(page)) {
    if (GRADIENT_UTILITY.test(token)) {
      found.push(finding("gradient", `class ${token}`));
    }
  }
  for (const { tag } of page.attributes) {
    if (tag === "lineargradient" || tag === "radialgradient") {
      found.push(finding("gradient", `<${tag}>`));
    }
  }
  return found;
}

function themeFindings(page: Scan): Finding[] {
  const found = page.attributes
    .filter((a) => a.name === "data-theme" && a.value !== "overlord")
    .map((a) => finding("theme", `data-theme="${a.value}" on <${a.tag}>`));
  if (!page.attributes.some((a) => a.tag === "html" && a.name === "data-theme")) {
    found.push(finding("theme", '<html> has no data-theme="overlord"'));
  }
  return found;
}

function formFindings(page: Scan, html: string): Finding[] {
  const found: Finding[] = [];
  if (page.forms.includes(false)) {
    found.push(finding("form", "a <form> without data-lavish-question"));
  }
  if (page.forms.length > 0 && !QUEUE_PROMPT.test(html)) {
    found.push(finding("form", "forms, and nothing calls window.lavish.queuePrompt"));
  }
  return found;
}

function whiteboardFindings(page: Scan): Finding[] {
  const found: Finding[] = [];
  for (const { tag, name, value } of page.attributes) {
    if (name === "data-lavish-whiteboard") {
      found.push(finding("whiteboard", `data-lavish-whiteboard on <${tag}>`));
    }
    if (name === "class" && value.split(WHITESPACE).includes("mermaid")) {
      found.push(finding("whiteboard", `a .mermaid container (<${tag}>)`));
    }
    if (tag === "script" && name === "src" && MERMAID.test(value)) {
      found.push(finding("whiteboard", `<script src="${value}">`));
    }
  }
  if (page.scripts.some((text) => MERMAID.test(text))) {
    found.push(finding("whiteboard", "a script that loads mermaid"));
  }
  return found;
}

function emojiFindings(html: string): Finding[] {
  const decoded = html.replace(NUMERIC_ENTITY, (whole, hex?: string, dec?: string) => {
    const code = hex === undefined ? Number(dec) : Number.parseInt(hex, 16);
    return code <= 0x10_ff_ff ? String.fromCodePoint(code) : whole;
  });
  const hit = EMOJI.exec(decoded)?.[0];
  return hit === undefined
    ? []
    : [finding("emoji", `emoji U+${(hit.codePointAt(0) ?? 0).toString(16).toUpperCase()}`)];
}

/** The findings of every static rule on `html`, rule by rule in `STATIC_RULES` order. */
export async function lintStatic(html: string): Promise<Finding[]> {
  const page = await scan(html);
  return [
    ...cdnFindings(page),
    ...colourFindings(page),
    ...emojiFindings(html),
    ...fontFindings(page),
    ...formFindings(page, html),
    ...gradientFindings(page),
    ...sizeFindings(page),
    ...themeFindings(page),
    ...whiteboardFindings(page),
  ];
}
