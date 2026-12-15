"use no memo";

// TanStack Table keeps its state in a store and hands back the same table object every render: the React compiler
// would memoize what the builder methods (`getRowModel`, `getIsSorted`…) returned and draw a stale table.

import { clampSize, fitSizes, layoutColumns } from "@overlord/core/table/sizing";
import type { RowData } from "@tanstack/react-table";
import { type RefObject, useRef, useState } from "react";
import { useStoredSizes } from "@/lib/storage";
import type { Col } from "./features";
import type { ListColumn, ListTable } from "./listTypes";
import { type ResizeProps, widthRef } from "./ResizeHandle";

/** The column widths the reader set, kept per browser under the table's `name`, and the room the table has. */
export type StoredWidths = {
  readonly sizes: Readonly<Record<string, number>>;
  /** Sets the widths; `persist` (the default) stores them, a drag in progress does not. */
  readonly setSizes: (next: Readonly<Record<string, number>>, persist?: boolean) => void;
  /** A drag in progress changes the widths on screen only; its end keeps them. */
  readonly dragging: RefObject<boolean>;
  /** The table's width, px, once measured: what the column widths fit in. */
  readonly room: number | null;
  /** The ref that measures `room` on the table's box. */
  readonly measureRoom: (el: HTMLElement | null) => (() => void) | undefined;
};

export function useStoredWidths(name: string): StoredWidths {
  const [sizes, setSizes] = useStoredSizes(`workspace.table.${name}.widths`);
  const [room, setRoom] = useState<number | null>(null);
  const [measureRoom] = useState(() => widthRef(setRoom));
  const dragging = useRef(false);
  return { dragging, measureRoom, room, setSizes, sizes };
}

/**
 * The shown columns' widths as drawn (none on a phone, where the columns take their own), and each resizable column's
 * handle: on the edge that moves as it resizes, kept within its bounds and the room.
 */
export function columnWidths<T extends RowData>({
  table,
  columns,
  leaves,
  primary,
  selectable,
  phone,
  stored,
}: {
  readonly table: ListTable<T>;
  readonly columns: readonly Col<T>[];
  /** The columns on screen, in their order. */
  readonly leaves: readonly ListColumn<T>[];
  readonly primary: string | undefined;
  readonly selectable: boolean;
  readonly phone: boolean;
  readonly stored: StoredWidths;
}) {
  const { sizes, setSizes, dragging, room } = stored;
  const defOf = (id: string) => columns.find((c) => c.id === id);
  const { lastFlex, sized, sizedRoom } = layoutColumns(
    leaves.map((c) => ({
      held: c.getSize(),
      id: c.id,
      maxSize: defOf(c.id)?.maxSize,
      minSize: defOf(c.id)?.minSize,
      resizable: c.getCanResize(),
      size: defOf(c.id)?.size,
    })),
    primary,
    room,
    selectable,
  );
  const widths = phone ? null : fitSizes(sized, sizedRoom);
  const resizeOf = (column: ListColumn<T>, i: number): ResizeProps | undefined => {
    const own = sized.find((c) => c.id === column.id);
    if (widths === null || own === undefined || !own.resizable) {
      return undefined;
    }
    return {
      edge: lastFlex > i ? "end" : "start",
      max: own.max,
      min: own.min,
      onDrag: (on) => {
        dragging.current = on;
        if (!on) {
          setSizes(sizes);
        }
      },
      onReset: () => column.resetSize(),
      onWidth: (px) =>
        // The layout as drawn is kept with the new width: stored sizes the table cannot fit would be fitted down again.
        table.setColumnSizing((old) => ({
          ...old,
          ...Object.fromEntries(
            sized
              .filter((c) => c.resizable && widths[c.id] !== c.size)
              .map((c) => [c.id, widths[c.id] ?? c.size]),
          ),
          [own.id]: clampSize({ columns: sized, drawn: widths, room: sizedRoom }, own.id, px),
        })),
      width: widths[own.id] ?? own.size,
    };
  };
  // View's Reset column widths, once any column can be resized.
  const reset =
    widths === null || !sized.some((c) => c.resizable)
      ? undefined
      : { held: sized.some((c) => c.id in sizes), reset: () => table.resetColumnSizing(true) };
  return { reset, resizeOf, widths };
}
