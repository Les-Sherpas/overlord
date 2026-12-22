import { useLayoutEffect, useRef, useState } from "react";

/** The rows ticked in a table, by id, and the choice of every row a server's view matches past the page. */
export type RowSelection = {
  readonly picked: readonly string[];
  /** Ticks or unticks the row `id`; `range` (a shift-click) sets every row on screen from the last one clicked to it. */
  readonly select: (id: string, on: boolean, range: boolean) => void;
  /** The rows on screen that are ticked, in their order: the ones acted on. */
  readonly chosen: readonly string[];
  /** Every row on screen is ticked. */
  readonly allOn: boolean;
  /** Ticks every row on screen (or none), dropping the choice of every matching row. */
  readonly pickAll: (on: boolean) => void;
  /** Offers to select all matching rows once the whole page is checked, or to go back to just this page. */
  readonly more: boolean;
  /** The reader chose every matching row, not only the page's. */
  readonly everything: boolean;
  readonly toggleEverything: () => void;
  /** Whether a matching action from this render can still be dispatched. */
  readonly canDispatchAll: () => boolean;
  /** Drops every tick and the choice of every matching row. */
  readonly clear: () => void;
};

export type ServerSelection = {
  /** The list and view, excluding the page and page size. */
  readonly scope: string;
  readonly total: number;
  /** False while rows are carried over from a previous request. */
  readonly ready: boolean;
};

type Selection = {
  readonly scope: string | undefined;
  readonly picked: readonly string[];
  readonly all: boolean;
  readonly anchor: string | null;
};

function emptySelection(scope: Selection["scope"]): Selection {
  return { all: false, anchor: null, picked: [], scope };
}

/**
 * Explicit ticks act on the checked rows on screen. All matching rows is a separate choice: it follows pagination,
 * but not a different server view, an explicit edit to the ticks or Clear. Placeholder rows cannot authorize actions.
 */
export function useRowSelection(
  onScreen: readonly string[],
  server: ServerSelection | undefined,
): RowSelection {
  const scope = server?.scope;
  const ready = server?.ready ?? true;
  const [held, setHeld] = useState(() => emptySelection(scope));
  let selection = held;
  if (selection.scope !== scope) {
    // Drop the previous selection before rendering the new view, even when it still displays the old page.
    selection = emptySelection(scope);
    setHeld(selection);
  }
  const picked = selection.all ? onScreen : selection.picked;
  const chosen = selection.all ? onScreen : onScreen.filter((id) => picked.includes(id));
  const allOn = onScreen.length > 0 && chosen.length === onScreen.length;
  const everything = ready && selection.all;
  const more =
    everything || (ready && server !== undefined && allOn && server.total > onScreen.length);
  const authorized = useRef<Selection | null>(null);
  useLayoutEffect(() => {
    if (!everything) return undefined;
    authorized.current = selection;
    return () => {
      authorized.current = null;
    };
  }, [everything, selection]);
  return {
    allOn,
    canDispatchAll: () => authorized.current === selection,
    chosen,
    clear: () => setHeld(emptySelection(scope)),
    everything,
    more,
    pickAll: (on) => {
      if (ready) setHeld({ ...emptySelection(scope), picked: on ? onScreen : [] });
    },
    picked,
    select: (id, on, range) => {
      if (!ready) return;
      setHeld((previous) => {
        const from = previous.anchor === null ? -1 : onScreen.indexOf(previous.anchor);
        const to = onScreen.indexOf(id);
        const touched =
          range && from !== -1 && to !== -1
            ? onScreen.slice(Math.min(from, to), Math.max(from, to) + 1)
            : [id];
        const ticks = previous.all ? onScreen : previous.picked;
        return {
          all: false,
          anchor: id,
          picked: on
            ? [...new Set([...ticks, ...touched])]
            : ticks.filter((p) => !touched.includes(p)),
          scope,
        };
      });
    },
    toggleEverything: () => {
      if (more) setHeld({ ...selection, all: !everything, picked: everything ? onScreen : [] });
    },
  };
}
