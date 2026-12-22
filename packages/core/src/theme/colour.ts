/**
 * Colour literals: the only values a theme may hold. A literal is a hex colour (3, 4, 6 or 8 digits) or one of the
 * functions `rgb()`, `rgba()`, `hsl()`, `hsla()` and `oklch()` over plain numbers. Nothing else is a colour here:
 * not a keyword, `var()`, `url()`, `calc()`, `color-mix()` or any text with a `;`, `{`, `}`, quote or backslash, so a
 * value that passes can be written into a custom property without opening a way out of the declaration.
 */

const MAX_LENGTH = 64;
const HEX = /^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/iu;
const FUNCTION = /^([a-zA-Z]+)\(([^()]*)\)$/u;
const WHITESPACE = String.raw`[ \t\n\f\r]`;
const SPACE = `${WHITESPACE}+`;
const WS = `${WHITESPACE}*`;
const COMMA = `${WS},${WS}`;
const NUMBER = String.raw`[+-]?(?:\d+(?:\.\d+)?|\.\d+)`;
const PERCENT = `${NUMBER}%`;
const NUMBER_OR_PERCENT = `${NUMBER}%?`;
const HUE = `${NUMBER}(?:deg|grad|rad|turn)?`;

function modern(first: string, second: string, third: string): string {
  return `${first}${SPACE}${second}${SPACE}${third}(?:${WS}/${WS}${NUMBER_OR_PERCENT})?`;
}

function legacy(first: string, second: string, third: string): string {
  return `${first}${COMMA}${second}${COMMA}${third}(?:${COMMA}${NUMBER_OR_PERCENT})?`;
}

function argumentsPattern(...alternatives: readonly string[]): RegExp {
  return new RegExp(`^${WS}(?:${alternatives.join("|")})${WS}$`, "iu");
}

const RGB = argumentsPattern(
  modern(NUMBER_OR_PERCENT, NUMBER_OR_PERCENT, NUMBER_OR_PERCENT),
  legacy(NUMBER, NUMBER, NUMBER),
  legacy(PERCENT, PERCENT, PERCENT),
);
const HSL = argumentsPattern(modern(HUE, PERCENT, PERCENT), legacy(HUE, PERCENT, PERCENT));
const OKLCH = argumentsPattern(modern(NUMBER_OR_PERCENT, NUMBER_OR_PERCENT, HUE));

/** Why `value` is not a colour literal; null when it is one. */
export function colourFault(value: string): string | null {
  if (value.length > MAX_LENGTH) {
    return `longer than ${MAX_LENGTH} characters`;
  }
  const text = value.trim();
  if (HEX.test(text)) {
    return null;
  }
  const call = FUNCTION.exec(text);
  const name = call?.[1]?.toLowerCase();
  const pattern =
    name === "rgb" || name === "rgba"
      ? RGB
      : name === "hsl" || name === "hsla"
        ? HSL
        : name === "oklch"
          ? OKLCH
          : null;
  if (pattern === null) {
    return "not a hex colour or an rgb(), hsl() or oklch() literal";
  }
  return pattern.test(call?.[2] ?? "") ? null : `invalid channels or separators in ${name}()`;
}

export function isColourLiteral(value: string): boolean {
  return colourFault(value) === null;
}

export type Rgb = readonly [number, number, number];

/** An sRGB colour with alpha, 0 to 255 per channel: what contrast is measured on. */
export type Rgba = { readonly rgb: Rgb; readonly alpha: number };

function channel(part: string): number {
  const n = Number.parseFloat(part);
  return Math.min(255, Math.max(0, part.endsWith("%") ? (n / 100) * 255 : n));
}

/** A hex or `rgb()` literal read as a colour; null for `hsl()` and `oklch()`, which contrast is not measured on. */
export function rgbaOf(value: string): Rgba | null {
  const text = value.trim();
  if (HEX.test(text)) {
    let digits = text.slice(1);
    if (digits.length <= 4) {
      digits = [...digits].map((d) => d + d).join("");
    }
    const n = (i: number) => Number.parseInt(digits.slice(i, i + 2), 16);
    return { alpha: digits.length === 8 ? n(6) / 255 : 1, rgb: [n(0), n(2), n(4)] };
  }
  const call = /^rgba?\(([^()]*)\)$/iu.exec(text);
  const args = call?.[1];
  if (args === undefined || !RGB.test(args)) {
    return null;
  }
  const parts = args.trim().split(/[\s,/]+/u);
  const [r = "0", g = "0", b = "0", a] = parts;
  const alpha = a === undefined ? 1 : Number.parseFloat(a) / (a.endsWith("%") ? 100 : 1);
  return { alpha: Math.min(1, Math.max(0, alpha)), rgb: [channel(r), channel(g), channel(b)] };
}

function linear(value: number): number {
  const c = value / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

function luminance([r, g, b]: Rgb): number {
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG 2's contrast ratio of two opaque colours. */
export function contrastRatio(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}
