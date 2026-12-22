import {
  type Arrow,
  type Cell,
  cellAt,
  isArrow,
  keyCard,
  type Layout,
  moveCard,
  resizeCard,
  sizeTo,
} from "@overlord/core/dashboard/layout";
import {
  createContext,
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
  useCallback,
  useContext,
  useRef,
  useState,
} from "react";

/** The grid's row unit and gap, in rem: the CSS and the pointer maths read the same two numbers. */
export const ROW_UNIT_REM = 6;
export const GAP_REM = 0.5;

/** What a card's head and corner need to move and resize it; `null` outside the grid, or in one column. */
export type CardChrome = {
  readonly cell: Cell;
  readonly dragging: boolean;
  readonly onHeadPointerDown: (e: PointerEvent<HTMLElement>) => void;
  readonly onResizePointerDown: (e: PointerEvent<HTMLElement>) => void;
  readonly onPointerMove: (e: PointerEvent<HTMLElement>) => void;
  readonly onPointerEnd: (e: PointerEvent<HTMLElement>) => void;
  readonly onGripKeyDown: (e: KeyboardEvent<HTMLElement>) => void;
};

export const ChromeContext = createContext<CardChrome | null>(null);

export function useChrome(): CardChrome | null {
  return useContext(ChromeContext);
}

type Gesture = {
  readonly kind: "move" | "resize";
  readonly pointerId: number;
  readonly ref: string;
  readonly start: Layout;
  readonly grab: { readonly col: number; readonly row: number };
  readonly metrics: { readonly width: number; readonly unit: number; readonly gap: number };
  next: Layout;
};

/** A press on a link, button or field inside a head is theirs, never the start of a drag (the grip is the exception). */
function isOwnControl(target: EventTarget | null): boolean {
  const el =
    target instanceof Element ? target.closest("a, button, input, select, textarea") : null;
  return el !== null && el.getAttribute("data-grip") === null;
}

function offsetOf(e: PointerEvent<HTMLElement>, grid: HTMLElement) {
  const rect = grid.getBoundingClientRect();
  return { x: e.clientX - rect.left, y: e.clientY - rect.top };
}

/**
 * The pointer and key gestures that move and resize cards on a grid. A gesture shows its result as `draft` while the
 * pointer is down and calls `commit` once, on release; an arrow key commits at once. `say` receives what a key did, for
 * a live region.
 */
export function useGridGestures({
  gridRef,
  layout,
  getLayout,
  commit,
  say,
}: {
  readonly getLayout: () => Layout;
  readonly gridRef: RefObject<HTMLElement | null>;
  readonly layout: Layout;
  readonly commit: (next: Layout) => void;
  readonly say: (message: string) => void;
}) {
  const [draft, setDraft] = useState<Layout | null>(null);
  const [active, setActive] = useState<string | null>(null);
  const gesture = useRef<Gesture | null>(null);

  const begin = useCallback(
    (kind: Gesture["kind"], ref: string, e: PointerEvent<HTMLElement>) => {
      const grid = gridRef.current;
      if (gesture.current !== null || grid === null || e.button !== 0) {
        return;
      }
      const start = getLayout();
      const cell = start[ref];
      if (cell === undefined) {
        return;
      }
      const root = Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
      const metrics = {
        gap: GAP_REM * root,
        unit: ROW_UNIT_REM * root,
        width: grid.clientWidth,
      };
      const rect = grid.getBoundingClientRect();
      const at = cellAt({ x: e.clientX - rect.left, y: e.clientY - rect.top }, metrics);
      gesture.current = {
        grab: { col: at.col - cell.col, row: at.row - cell.row },
        kind,
        metrics,
        next: start,
        pointerId: e.pointerId,
        ref,
        start,
      };
      e.currentTarget.setPointerCapture(e.pointerId);
      setActive(ref);
    },
    [getLayout, gridRef],
  );

  const move = useCallback(
    (e: PointerEvent<HTMLElement>) => {
      const g = gesture.current;
      const grid = gridRef.current;
      const cell = g?.start[g.ref];
      if (g === null || g.pointerId !== e.pointerId || grid === null || cell === undefined) {
        return;
      }
      const offset = offsetOf(e, grid);
      g.next =
        g.kind === "move"
          ? moveCard(g.start, g.ref, {
              col: cellAt(offset, g.metrics).col - g.grab.col,
              row: cellAt(offset, g.metrics).row - g.grab.row,
            })
          : resizeCard(g.start, g.ref, sizeTo(cell, offset, g.metrics));
      setDraft(g.next);
    },
    [gridRef],
  );

  const end = useCallback(
    (e: PointerEvent<HTMLElement>) => {
      const g = gesture.current;
      if (g === null || g.pointerId !== e.pointerId) {
        return;
      }
      gesture.current = null;
      setActive(null);
      setDraft(null);
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      if (g.next !== g.start && e.type !== "pointercancel") {
        commit(g.next);
      }
    },
    [commit],
  );

  const keyed = useCallback(
    (ref: string, e: KeyboardEvent<HTMLElement>) => {
      if (!isArrow(e.key)) {
        return;
      }
      e.preventDefault();
      const current = getLayout();
      const next = keyCard(current, ref, e.key as Arrow, e.shiftKey);
      const cell = next[ref];
      if (next !== current && cell !== undefined) {
        commit(next);
        say(`column ${cell.col + 1}, row ${cell.row + 1}, ${cell.w} by ${cell.h} cells`);
      }
    },
    [commit, getLayout, say],
  );

  const chromeOf = (ref: string, cell: Cell): CardChrome => ({
    cell,
    dragging: active === ref,
    onGripKeyDown: (e) => keyed(ref, e),
    onHeadPointerDown: (e) => {
      if (!isOwnControl(e.target)) {
        begin("move", ref, e);
      }
    },
    onPointerEnd: end,
    onPointerMove: move,
    onResizePointerDown: (e) => begin("resize", ref, e),
  });

  return { chromeOf, shown: draft ?? layout };
}
