/**
 * Overlord's palette for an artifact page (spec §5, "The injected theme"): daisyUI v5's variables set from
 * `web/src/tokens.css`'s tokens as literal colours, since a page in a sandboxed frame cannot read the app's variables.
 * Light is the default; `[data-overlord-scheme="dark"]`, which the bridge sets, is the dark block. Doubled `:root`, and
 * the same under every `[data-theme]`, outrank whatever daisyUI theme the page picked. A token the mapping names that
 * `tokens.css` lacks, or no longer spells `rgb(r g b)`, fails the build. Pure: the kit (`artifact-kit.ts`) and its test
 * share it.
 */

export type Rgb = readonly [number, number, number];

/**
 * Each daisyUI colour and the `tokens.css` token it takes: one for both schemes, or `[light, dark]`. The status colours
 * take the text-safe tokens (`ok`, `warn`, `destructive`), since daisyUI draws `text-success` and `btn-outline-error`
 * with them; `-core` is never for text. The light page is `reading`, not pure white; the border `base-300` is the strong
 * one, so a card on `base-200` keeps an edge.
 */
export const COLOURS = {
  "base-100": ["reading", "card"],
  "base-200": "background",
  "base-300": "border-strong",
  "base-content": "foreground",
  primary: "primary",
  secondary: "purple",
  accent: "accent-border",
  neutral: "muted-foreground",
  info: "info",
  success: "ok",
  warning: "warn",
  error: "destructive",
} as const satisfies Record<string, string | readonly [string, string]>;

/** The tokens `COLOURS` names, for both schemes. */
export const COLOUR_TOKENS: readonly string[] = Object.values(COLOURS).flat();

/** The colours text is drawn on: each has a `-content` colour. */
export const FILLED = [
  "primary",
  "secondary",
  "accent",
  "neutral",
  "info",
  "success",
  "warning",
  "error",
] as const;

const FONT_SANS = '"Geist Variable", ui-sans-serif, system-ui, sans-serif';
const FONT_MONO = '"Geist Mono Variable", ui-monospace, "SF Mono", Menlo, monospace';
const DECLARATION = /^\s*--([\w-]+):\s*rgb\((\d+) (\d+) (\d+)\);/gmu;
const RADIUS = /--radius:\s*([\d.]+)rem;/u;

type Declaration = readonly [string, string];

/** The body of `tokens.css`'s top-level `opener {` block, up to its closing brace at the line's start. */
function block(css: string, opener: string): string {
  const start = css.indexOf(`\n${opener} {`);
  if (start === -1) {
    throw new Error(`web/src/tokens.css has no \`${opener} {\` block`);
  }
  return css.slice(start, css.indexOf("\n}", start + 1));
}

/** Every `--name: rgb(r g b);` of a block. */
function tokensOf(body: string): Map<string, Rgb> {
  return new Map(
    [...body.matchAll(DECLARATION)].map(([, name = "", r = "", g = "", b = ""]) => [
      name,
      [Number(r), Number(g), Number(b)] as const,
    ]),
  );
}

function channel(value: number): number {
  const c = value / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

function luminance([r, g, b]: Rgb): number {
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

/** WCAG 2's contrast ratio of two colours. */
export function contrast(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

function rgb([r, g, b]: Rgb): string {
  return `rgb(${r} ${g} ${b})`;
}

/** The `tokens.css` token a daisyUI colour takes in the `scheme` block. */
function tokenOf(name: keyof typeof COLOURS, scheme: string): string {
  const token: string | readonly [string, string] = COLOURS[name];
  return typeof token === "string" ? token : token[scheme === ".dark" ? 1 : 0];
}

/** Token `name` of the `scheme` block; the build fails without it. */
function pick(tokens: ReadonlyMap<string, Rgb>, name: string, scheme: string): Rgb {
  const value = tokens.get(name);
  if (value === undefined) {
    throw new Error(`web/src/tokens.css: --${name} is not a literal rgb() in the ${scheme} block`);
  }
  return value;
}

/** The text colour for `fill`: `primary-foreground` on primary, else `card` or `foreground`, whichever reads better. */
function contentOf(
  name: (typeof FILLED)[number],
  tokens: ReadonlyMap<string, Rgb>,
  scheme: string,
): Rgb {
  if (name === "primary") {
    return pick(tokens, "primary-foreground", scheme);
  }
  const fill = pick(tokens, tokenOf(name, scheme), scheme);
  const card = pick(tokens, "card", scheme);
  const foreground = pick(tokens, "foreground", scheme);
  return contrast(fill, card) >= contrast(fill, foreground) ? card : foreground;
}

/** daisyUI's colour variables for one scheme's tokens. */
function paletteOf(tokens: ReadonlyMap<string, Rgb>, scheme: string): Declaration[] {
  return [
    ...(Object.keys(COLOURS) as (keyof typeof COLOURS)[]).map(
      (name): Declaration => [`--color-${name}`, rgb(pick(tokens, tokenOf(name, scheme), scheme))],
    ),
    ...FILLED.map(
      (name): Declaration => [`--color-${name}-content`, rgb(contentOf(name, tokens, scheme))],
    ),
  ];
}

/** Shape and type: the radii from `--radius` as the app scales it (fields and buttons `lg`, cards `xl`), flat, Geist. */
function shapeOf(root: string): Declaration[] {
  const radius = Number(RADIUS.exec(root)?.[1] ?? Number.NaN);
  if (!Number.isFinite(radius)) {
    throw new Error("web/src/tokens.css: --radius is not a rem length in the :root block");
  }
  return [
    ["--radius-selector", `${radius * 0.5}rem`],
    ["--radius-field", `${radius}rem`],
    ["--radius-box", `${radius * 1.5}rem`],
    ["--size-selector", "0.25rem"],
    ["--size-field", "0.25rem"],
    ["--border", "1px"],
    ["--depth", "0"],
    ["--noise", "0"],
    ["--font-sans", FONT_SANS],
    ["--font-mono", FONT_MONO],
  ];
}

function rule(selector: string, declarations: readonly Declaration[]): string {
  return `${selector} {\n${declarations.map(([name, value]) => `  ${name}: ${value};`).join("\n")}\n}`;
}

/** The theme's CSS, without its `@font-face` rules (`artifact-kit.ts` adds them). */
export function renderTheme(tokensCss: string): string {
  const root = block(tokensCss, ":root");
  const light = tokensOf(root);
  const dark = tokensOf(block(tokensCss, ".dark"));
  return `${[
    "/* Generated from web/src/tokens.css by web/scripts/artifact-theme.ts: change the token data in packages/core/src/tokens. */",
    rule(":root:root,\n:root:root [data-theme]", [
      ["color-scheme", "light"],
      ...paletteOf(light, ":root"),
      ...shapeOf(root),
      ["font-family", "var(--font-sans)"],
    ]),
    rule(
      ':root:root[data-overlord-scheme="dark"],\n:root:root[data-overlord-scheme="dark"] [data-theme]',
      [["color-scheme", "dark"], ...paletteOf(dark, ".dark")],
    ),
    rule("html", [
      ["background", "var(--color-base-100)"],
      ["color", "var(--color-base-content)"],
    ]),
    rule("code,\nkbd,\nsamp,\npre", [["font-family", "var(--font-mono)"]]),
  ].join("\n\n")}\n`;
}
