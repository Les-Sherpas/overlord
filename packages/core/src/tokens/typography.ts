import type { TokenGroup } from "./declaration";

export const fontSans = '"Geist Variable", ui-sans-serif, system-ui, sans-serif';
export const fontMono = '"Geist Mono Variable", ui-monospace, "SF Mono", Menlo, monospace';

/**
 * The Reading setting's default face: JetBrains Mono (ligatures, OFL) with a Nerd Font symbols subset behind it for
 * powerline and devicon glyphs, then the system mono. Both are bundled, so the first paint needs no fetch.
 */
export const fontReadingMono =
  '"JetBrains Mono Variable", "Nerd Symbols Subset", ui-monospace, monospace';

/** The body size: 13px, since the UI face is monospaced and a mono 14px runs a third wider than the same sans. */
export const textSm = { lineHeight: "1.5", size: "0.8125rem" } as const;

/** An extra step under the base scale: size and line height. */
export const text2xs = { lineHeight: "1.4", size: "0.6875rem" } as const;

/**
 * The Reading setting (Settings → Reading) as `data-reading-*` on the root element; these are its defaults. The chat's
 * sizes derive from the setting: every one in rem, so the browser's text size, page zoom and (on iOS) Dynamic Type
 * through `--os-text-scale` reach them. Secondary text (names, times, tool rows) scales with the body: 11.7, 10 and 9.2 px
 * at the default.
 */
export const readingDefaults: TokenGroup = {
  values: {
    "chat-size": "calc(1rem / 1.2)",
    "chat-leading": "1.6",
    "chat-para": "1em",
    "measure-em": "36",
    "reading-font": fontReadingMono,
    "reading-ligatures": "contextual",
    "reading-adjust": "ex-height 0.5",
    "chat-text": "calc(var(--chat-size) * var(--os-text-scale, 1))",
    "chat-label": "calc(var(--chat-text) * 0.875)",
    "chat-meta": "calc(var(--chat-text) * 0.75)",
    "chat-micro": "calc(var(--chat-text) * 0.6875)",
    "composer-text": "var(--chat-text)",
  },
};

/**
 * On a touch screen the composer and the chips drawn over it share one size: the chat's, never under 16px, where iOS Safari zooms the page on focus.
 */
export const coarseComposerText = "max(1rem, var(--chat-text))";

/**
 * On a touch screen the chat's small print (event lines, times, the names over a message) never drops under 11px, the
 * smallest a phone reads at arm's length: the desk's ratios to the chat's size would draw it at 9 to 10px there.
 */
export const coarseChatMeta = "max(0.6875rem, calc(var(--chat-text) * 0.75))";
export const coarseChatMicro = "max(0.6875rem, calc(var(--chat-text) * 0.6875))";
