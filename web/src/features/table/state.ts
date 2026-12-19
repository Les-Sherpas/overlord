import {
  type Band,
  bandOf,
  type ColumnVisibility,
  columnVisibility,
  DEFAULT_WIDTH,
} from "@overlord/core/table/columnVisibility";
import {
  type ColumnVisibilityState,
  functionalUpdate,
  type OnChangeFn,
  type RowData,
} from "@tanstack/react-table";
import { useSyncExternalStore } from "react";
import { useStoredList } from "@/lib/storage";
import type { Col } from "./features";

function subscribeResize(onChange: () => void): () => void {
  window.addEventListener("resize", onChange);
  return () => window.removeEventListener("resize", onChange);
}

/**
 * The window's width band, live: it changes only when a resize crosses a breakpoint, so one within a band redraws
 * nothing. A wide desktop where there is no window to read (a test, the server).
 */
function useBand(): Band {
  return useSyncExternalStore(
    subscribeResize,
    () => bandOf(window.innerWidth || DEFAULT_WIDTH),
    () => "lg",
  );
}

type UseVisibilityOptions = {
  /** The columns hidden until the reader says otherwise. */
  readonly defaultHidden?: readonly string[];
  /** The table's measured width, px (`fromRoom`); null before it is measured. */
  readonly room?: number | null;
};

/**
 * Which columns show (`columnVisibility`), the reader's own choices remembered per browser under `key`. `narrow` lists
 * the columns the window hides; `aside` the ids a phone draws on the second line, bar those the reader hid; `phone`
 * says the window is below `sm`.
 */
export function useColumnVisibility<T extends RowData>(
  key: string,
  columns: readonly Col<T>[],
  rows: readonly T[],
  { defaultHidden = [], room = null }: UseVisibilityOptions = {},
): Omit<ColumnVisibility<Col<T>>, "hiddenAfter"> & {
  readonly onVisibilityChange: OnChangeFn<ColumnVisibilityState>;
} {
  const band = useBand();
  const [hidden, setHidden] = useStoredList(key, defaultHidden);
  const { hiddenAfter, ...shown } = columnVisibility(band, columns, rows, { hidden, room });
  return {
    ...shown,
    onVisibilityChange: (updater) =>
      setHidden(hiddenAfter(functionalUpdate(updater, shown.visibility))),
  };
}
