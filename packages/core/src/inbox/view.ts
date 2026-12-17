import type { TodoCounts } from "@overlord/api/client/types.gen";
import { MESSAGE_SOURCES } from "@overlord/api/messages";
import { sameFilters } from "../table/filters";
import type { View } from "../table/view";
import { BANDS } from "./bands";
import { viewText } from "./view.i18n";

/**
 * The Inbox's view with nothing in its URL: every todo the user can act on (needs them, in hand, later), the closed ones
 * (postponed, stale, noise, done, cancelled) hidden; the most pressing level first, then the oldest. The server reads this
 * view — the page sends it, never applies it.
 */
export const INBOX_VIEW: View = {
  filters: { band: ["needs", "hand", "later"] },
  group: null,
  q: "",
  sort: [
    { desc: false, id: "level" },
    { desc: true, id: "age" },
  ],
};

/**
 * The Messages page's Needs reply filter: the inbound messages the messaging scouts found that the user can still act on
 * (the open bands of their sources, the same request the old Messages page read), grouped by where each stands on its
 * reply (to answer, then answered: a reply went out though the todo is still open) and the oldest first. The server
 * pages it like any view, so every message is reachable.
 */
export const NEEDS_REPLY_VIEW: View = {
  filters: { band: ["needs", "hand", "later"], source: [...MESSAGE_SOURCES] },
  group: "reply",
  q: "",
  sort: [{ desc: true, id: "age" }],
};

/** Whether the view's filters are the Needs reply filter's: its chip is then on. */
export function needsReplyOn(view: View): boolean {
  return sameFilters(view.filters, NEEDS_REPLY_VIEW.filters);
}

/** The view with the Needs reply filter switched on (its filters, grouping and order) or off (the default's), the words kept. */
export function withNeedsReply(view: View, on: boolean): View {
  const base = on ? NEEDS_REPLY_VIEW : INBOX_VIEW;
  return { ...base, q: view.q };
}

/**
 * The toolbar's count: the todos the view shows, and how many its Attention filter leaves out under every other
 * filter ("312 todos · 121 closed hidden"), so the total never reads as the whole inbox's.
 */
export function shownCount(
  total: number,
  view: View,
  counts: TodoCounts | undefined,
  noun: (n: number) => string,
): string {
  const shown = `${total} ${noun(total)}`;
  const bands = view.filters.band ?? [];
  if (counts === undefined || bands.length === 0) {
    return shown;
  }
  const out = BANDS.filter((b) => !bands.includes(b));
  const hidden = out.reduce((n, b) => n + (counts.band[b] ?? 0), 0);
  if (hidden === 0) {
    return shown;
  }
  return viewText(out.length === 1 && out[0] === "closed" ? "hiddenClosed" : "hiddenOther", {
    hidden,
    shown,
  });
}
