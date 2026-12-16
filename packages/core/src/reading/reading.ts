/**
 * The Reading setting: how this device sets the chat's text (size, line length, spacing, face, long code lines), per
 * docs/research/chat-readability.md §9, whether the chat shows its navigator (contents or minimap), and the size of
 * the interface's text outside the chat. This is the model: its choices, defaults, stored form and the rule for a
 * change. Where it is kept and how it is drawn are the app's.
 */
import { z } from "zod";

export const READING_SIZES = ["xs", "s", "m", "l", "xl"] as const;
/**
 * What each interface text size multiplies the interface's type by (`--ui-text-scale`, `index.css`): the chat's own
 * steps' ratios to M (14, 15, 16, 18 and 20 px over 16), so both controls move by the same amounts. The chat does not
 * read it.
 */
export const UI_TEXT_SCALES: Readonly<Record<(typeof READING_SIZES)[number], number>> = {
  l: 1.125,
  m: 1,
  s: 0.9375,
  xl: 1.25,
  xs: 0.875,
};
/** `fluid` fills the page beside the navigator and the right pane; the others cap the line at a measure. */
const WIDTHS = ["fluid", "narrow", "normal", "wide"] as const;
const SPACINGS = ["tight", "normal", "relaxed"] as const;
export const READING_FONTS = ["mono", "geist", "atkinson", "literata"] as const;
/** The conversation's navigator: none, a table of contents, or a minimap. */
const NAVIGATORS = ["off", "contents", "minimap"] as const;
/** How the minimap draws the conversation: VS Code's texture of lines, or soft blocks. */
export const MINIMAP_LOOKS = ["code", "blocks"] as const;
export type MinimapLook = (typeof MINIMAP_LOOKS)[number];
/** A line of code too long for the column: it scrolls inside its block, or wraps onto the next line. */
const CODE_LINES = ["scroll", "wrap"] as const;
/** Whether the empty message box proposes the next message omp predicts. */
const SUGGESTIONS = ["on", "off"] as const;

export type Reading = {
  readonly code: (typeof CODE_LINES)[number];
  readonly size: (typeof READING_SIZES)[number];
  readonly width: (typeof WIDTHS)[number];
  readonly spacing: (typeof SPACINGS)[number];
  readonly font: (typeof READING_FONTS)[number];
  readonly navigator: (typeof NAVIGATORS)[number];
  readonly minimapLook: MinimapLook;
  readonly suggest: (typeof SUGGESTIONS)[number];
  /** The text size of everything outside the chat: navigation, cards, settings, the dashboard. */
  readonly ui: (typeof READING_SIZES)[number];
};

export const DEFAULT_READING: Reading = {
  code: "scroll",
  font: "mono",
  minimapLook: "code",
  navigator: "off",
  size: "m",
  spacing: "normal",
  suggest: "on",
  ui: "m",
  width: "fluid",
};

export const READING_KEY = "overlord-reading";

/** A stored choice another version wrote, or that was edited by hand, keeps every field it still names right. */
const schema = z.object({
  code: z.enum(CODE_LINES).catch(DEFAULT_READING.code),
  // A stored choice with no face was made when Geist was the only one.
  font: z.enum(READING_FONTS).catch(DEFAULT_READING.font).default("geist"),
  minimapLook: z.enum(MINIMAP_LOOKS).catch(DEFAULT_READING.minimapLook),
  navigator: z.enum(NAVIGATORS).catch(DEFAULT_READING.navigator),
  size: z.enum(READING_SIZES).catch(DEFAULT_READING.size),
  spacing: z.enum(SPACINGS).catch(DEFAULT_READING.spacing),
  suggest: z.enum(SUGGESTIONS).catch(DEFAULT_READING.suggest),
  ui: z.enum(READING_SIZES).catch(DEFAULT_READING.ui),
  width: z.enum(WIDTHS).catch(DEFAULT_READING.width),
});

/** The setting a stored string holds; the defaults for none or an unreadable one. */
export function parseReading(raw: string | null): Reading {
  if (raw === null) {
    return DEFAULT_READING;
  }
  try {
    const parsed = schema.safeParse(JSON.parse(raw));
    return parsed.success ? parsed.data : DEFAULT_READING;
  } catch {
    return DEFAULT_READING;
  }
}

/** `reading` with `change` applied; null once every field is back to its default, the state that stores nothing. */
export function storedReadingAfter(reading: Reading, change: Partial<Reading>): Reading | null {
  const next = { ...reading, ...change };
  const same = (Object.keys(DEFAULT_READING) as (keyof Reading)[]).every(
    (k) => next[k] === DEFAULT_READING[k],
  );
  return same ? null : next;
}
