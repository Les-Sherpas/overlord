import type { Todo } from "@overlord/api/client/types.gen";

/**
 * What the user has to do about a todo, as overlordd computes it at the request's own clock: `needs` (new, a question, an
 * error), `hand` (being investigated, or carried by a ticket), `later` (new at a low level and untouched
 * for two weeks), or `closed` (postponed, stale, noise, done, cancelled: nothing to act on, off the default list). The server puts the
 * band on every row (`crates/overlord/src/todo/query.rs`), so the page draws it and never recomputes it from a
 * browser's clock.
 */
export type Band = Todo["band"];

/** The bands in reading order. */
export const BANDS: readonly Band[] = ["needs", "hand", "later", "closed"];

/** Each band's name in the Attention filter. */
export const BAND_LABELS: Readonly<Record<Band, string>> = {
  closed: "Closed",
  hand: "In hand",
  later: "Later",
  needs: "Needs you",
};
