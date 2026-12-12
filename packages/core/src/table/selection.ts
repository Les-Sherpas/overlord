import { useRef, useState } from "react";

/** The rows ticked in a table, by id, and the choice of every row a server's view matches past the page. */
export type RowSelection = {
  readonly picked: readonly string[];
  /** Ticks or unticks the row `id`; `range` (a shift-click) sets every row on screen from the last one clicked to it. */
  readonly select: (id: string, on: boolean, range: boolean) => void;
  /** Replaces the ticks (the Escape key clears them). */
  readonly setPicked: (ids: readonly string[]) => void;
  /** The rows on screen that are ticked, in their order: the ones acted on. */
  readonly chosen: readonly string[];
  /** Every row on screen is ticked. */
  readonly allOn: boolean;
  /** Ticks every row on screen (or none), dropping the choice of every matching row. */
  readonly pickAll: (on: boolean) => void;
  /** Every row the server matches, past this page: offered once the whole page is checked, lost as soon as it is not. */
  readonly more: boolean;
  /** The reader chose every matching row, not only the page's. */
  readonly everything: boolean;
  readonly toggleEverything: () => void;
  /** Drops every tick and the choice of every matching row. */
  readonly clear: () => void;
};

/**
 * The rows ticked, by id. Only the rows on screen (`onScreen`, in their order) are ever acted on: a row a later search
 * hides keeps its tick but leaves the selection until it shows again. A shift-click sets every row on screen from the
 * last one clicked to it. `serverTotal`, the rows a server's view matches, lets the reader choose them all once the
 * page is all checked.
 */
export function useRowSelection(
  onScreen: readonly string[],
  serverTotal: number | undefined,
): RowSelection {
  const [picked, setPicked] = useState<readonly string[]>([]);
  const [wantAll, setWantAll] = useState(false);
  const anchor = useRef<string | null>(null);
  const select = (id: string, on: boolean, range: boolean) => {
    const from = anchor.current === null ? -1 : onScreen.indexOf(anchor.current);
    const to = onScreen.indexOf(id);
    const touched =
      range && from !== -1 && to !== -1
        ? onScreen.slice(Math.min(from, to), Math.max(from, to) + 1)
        : [id];
    setPicked((now) =>
      on ? [...new Set([...now, ...touched])] : now.filter((p) => !touched.includes(p)),
    );
    anchor.current = id;
  };
  const chosen = onScreen.filter((id) => picked.includes(id));
  const allOn = onScreen.length > 0 && chosen.length === onScreen.length;
  const more = serverTotal !== undefined && allOn && serverTotal > onScreen.length;
  return {
    allOn,
    chosen,
    clear: () => {
      setPicked([]);
      setWantAll(false);
    },
    everything: more && wantAll,
    more,
    pickAll: (on) => {
      setPicked(on ? onScreen : []);
      setWantAll(false);
    },
    picked,
    select,
    setPicked,
    toggleEverything: () => setWantAll(!wantAll),
  };
}
