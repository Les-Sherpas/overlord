import type { PinView } from "@overlord/api/client/types.gen";
import { ago, instant } from "../time";

/** How many notes of a long Keep in mind show before "Show N more". */
export const NOTES_SHOWN = 5;

/** A note pinned this recently is "just added": it starts open and holds a highlight for a moment. */
export const FRESH_MS = 90_000;

/** How long a just-added note keeps its highlight. */
export const FRESH_HIGHLIGHT_MS = 5_000;

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

/** A note's level as the stack draws it: bars of four filled (a shape, so colour is never the only signal), its word and its tone. */
export type LevelView = {
  readonly bars: 0 | 1 | 2 | 3 | 4;
  readonly word: string;
  readonly tone: "danger" | "warn" | "quiet";
};

/** Only critical and high carry a tone; the stack stays quiet until a note needs the owner. */
export function levelView(level: string): LevelView {
  switch (level) {
    case "CRITICAL":
      return { bars: 4, tone: "danger", word: "critical" };
    case "HIGH":
      return { bars: 3, tone: "warn", word: "high" };
    case "MEDIUM":
      return { bars: 2, tone: "quiet", word: "medium" };
    case "LOW":
      return { bars: 1, tone: "quiet", word: "low" };
    default:
      return { bars: 0, tone: "quiet", word: "no level" };
  }
}

/** Whether `pin` was pinned within `FRESH_MS` of `now`. */
export function isFresh(pin: Pick<PinView, "created">, now: number): boolean {
  const created = instant(pin.created);
  return created !== null && now - created >= 0 && now - created < FRESH_MS;
}

/** How an expiry reads: quiet while far, plain inside a day, warn inside an hour, "expired" once past. */
export type ExpiryView = {
  readonly text: string;
  readonly tone: "quiet" | "plain" | "soon" | "expired";
};

/** A note's expiry as the stack shows it; null for a note that never expires. */
export function noteExpiry(expires: string | null, now: number): ExpiryView | null {
  const at = instant(expires);
  if (at === null) {
    return null;
  }
  const left = at - now;
  if (left <= 0) {
    return { text: "expired", tone: "expired" };
  }
  const text = ago(at, now);
  if (left < HOUR_MS) {
    return { text, tone: "soon" };
  }
  return { text, tone: left < DAY_MS ? "plain" : "quiet" };
}

/** A link as its chip reads it: the host and the last two path parts; the whole URL stays in the link's title. */
export function shortLink(link: string): string {
  try {
    const url = new URL(link);
    const parts = url.pathname.split("/").filter((part) => part !== "");
    const tail = parts.slice(-2).map((part) => `/${part}`);
    return `${url.host.replace(/^www\./u, "")}${tail.join("")}`;
  } catch {
    return link;
  }
}

/** The part of `rows` that shows: all of them once `all`, else the first `NOTES_SHOWN`. */
export function shownRows<T>(rows: readonly T[], all: boolean): readonly T[] {
  return all ? rows : rows.slice(0, NOTES_SHOWN);
}
