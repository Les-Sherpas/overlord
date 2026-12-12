import type { TodoCounts } from "@overlord/api/client/types.gen";

/** How many todos of the view wait on the owner, ask them something, or have failed: the line over the table. */
export type Glance = {
  /** In the Attention filter's `needs` band: new, asking or failed. */
  readonly needs: number;
  /** In the `ask` state: waiting on the owner's answer. */
  readonly asking: number;
  /** In the `error` state: an agent's work on it failed. */
  readonly failed: number;
};

/**
 * The glance over the Inbox, from the server's counts under every other filter (the page's tabs and menus read the
 * same ones): undefined until the first page is read. Overdue commitments are not counted: the server tallies no due
 * dates, and the page's rows are only one page of them.
 */
export function glanceOf(counts: TodoCounts | undefined): Glance | undefined {
  if (counts === undefined) {
    return undefined;
  }
  return {
    asking: counts.state.ask ?? 0,
    failed: counts.state.error ?? 0,
    needs: counts.band.needs ?? 0,
  };
}
