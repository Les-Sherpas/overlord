import type { TokenGroup } from "./declaration";

// i18n-ignore: CSS value
export const fontSans = '"Geist Variable", ui-sans-serif, system-ui, sans-serif';
// i18n-ignore: CSS value
export const fontMono = '"Geist Mono Variable", ui-monospace, "SF Mono", Menlo, monospace';

/**
 * The Reading setting's default face: JetBrains Mono (ligatures, OFL) with a Nerd Font symbols subset behind it for
 * powerline and devicon glyphs, then the system mono. Both are bundled, so the first paint needs no fetch.
 */
export const fontReadingMono =
  // i18n-ignore: CSS value
  '"JetBrains Mono Variable", "Nerd Symbols Subset", ui-monospace, monospace';

/**
 * Every font size in the web app is its design size times 1.15. The interface (the text scale below and the few
 * literal sizes in components) reads it as `--type-scale`, which also carries Settings → Reading's interface text size;
 * the chat (its sizes, their floors, the Reading setting's steps in `index.css`) reads it as `--chat-type-scale`, which
 * does not, so the chat follows its own text size alone. Spacing, icons and control heights stay on the root rem, so
 * only type grows. Line heights are ratios and follow.
 */
export const TYPE_SCALE = 1.15;

/** An interface design size in rem, scaled: `calc(<rem>rem * var(--type-scale))`. */
export function scaledRem(rem: number): string {
  // i18n-ignore: CSS value
  return `calc(${rem}rem * var(--type-scale))`;
}

/** A chat design size in rem, scaled without the interface text size: `calc(<rem>rem * var(--chat-type-scale))`. */
function chatScaledRem(rem: number): string {
  // i18n-ignore: CSS value
  return `calc(${rem}rem * var(--chat-type-scale))`;
}

/**
 * The text scale every `text-*` utility reads, at its design size (rem) with a unitless line height: Tailwind's own
 * steps, but `sm` is 13px, the body size, since the UI face is monospaced and a mono 14px runs a third wider than the
 * same sans, and `2xs` (11px) is an extra step under the scale.
 */
export const textScale: Readonly<
  Record<string, { readonly rem: number; readonly lineHeight: string }>
> = {
  "2xs": { lineHeight: "1.4", rem: 0.6875 },
  xs: { lineHeight: "calc(1 / 0.75)", rem: 0.75 },
  sm: { lineHeight: "1.5", rem: 0.8125 },
  base: { lineHeight: "1.5", rem: 1 },
  lg: { lineHeight: "calc(1.75 / 1.125)", rem: 1.125 },
  xl: { lineHeight: "calc(1.75 / 1.25)", rem: 1.25 },
  "2xl": { lineHeight: "calc(2 / 1.5)", rem: 1.5 },
  "3xl": { lineHeight: "calc(2.25 / 1.875)", rem: 1.875 },
  "4xl": { lineHeight: "calc(2.5 / 2.25)", rem: 2.25 },
  "5xl": { lineHeight: "1", rem: 3 },
  "6xl": { lineHeight: "1", rem: 3.75 },
  "7xl": { lineHeight: "1", rem: 4.5 },
  "8xl": { lineHeight: "1", rem: 6 },
  "9xl": { lineHeight: "1", rem: 8 },
};

/**
 * The Reading setting (Settings → Reading) as `data-reading-*` on the root element; these are its defaults. The chat's
 * sizes derive from the setting: every one in rem, so the browser's text size, page zoom and (on iOS) Dynamic Type
 * through `--os-text-scale` reach them. Secondary text (names, times, tool rows) scales with the body: 13.4px for
 * labels at the default. The small print (event lines, times, the names over a message) never drops under the 2xs size
 * (12.65px), at the desk or on a phone: DESIGN.md's meta size; the ratios alone would draw it smaller.
 *
 * The composer reads `--chat-text` too (`COMPOSER_TEXT`), at every size and on a touch screen: one token, so what is typed
 * is as large as what is read.
 */
export const readingDefaults: TokenGroup = {
  values: {
    "chat-size": "calc(1rem / 1.2 * var(--chat-type-scale))",
    "chat-leading": "1.6",
    "chat-para": "1em",
    "measure-em": "36",
    "reading-font": fontReadingMono,
    "reading-ligatures": "contextual",
    "reading-adjust": "ex-height 0.5",
    "chat-text": "calc(var(--chat-size) * var(--os-text-scale, 1))",
    "chat-label": "calc(var(--chat-text) * 0.875)",
    "chat-meta": `max(${chatScaledRem(0.6875)}, calc(var(--chat-text) * 0.75))`,
    "chat-micro": `max(${chatScaledRem(0.6875)}, calc(var(--chat-text) * 0.6875))`,
  },
};
