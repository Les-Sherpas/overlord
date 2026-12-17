import type { Todo } from "@overlord/api/client/types.gen";
import { filtersText } from "./filters.i18n";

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

/** A band's name in the Attention filter. */
export function bandLabel(band: Band): string {
  switch (band) {
    case "closed":
      return filtersText("bandClosed");
    case "hand":
      return filtersText("bandHand");
    case "later":
      return filtersText("bandLater");
    default:
      return filtersText("bandNeeds");
  }
}
