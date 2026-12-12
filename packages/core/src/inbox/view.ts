import type { TodoCounts } from "@overlord/api/client/types.gen";
import type { View } from "../table/view";
import { BANDS } from "./bands";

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
  const which = out.length === 1 && out[0] === "closed" ? "closed" : "in other bands";
  return `${shown} · ${hidden} ${which} hidden`;
}
