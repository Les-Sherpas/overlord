import type { DashboardCell } from "@overlord/api/dashboard/layout";
import {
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
  useLayoutEffect,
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
  readonly onGripKeyDown: (e: KeyboardEvent<HTMLElement>) => void;
};

export const ChromeContext = createContext<CardChrome | null>(null);

export function useChrome(): CardChrome | null {
  return useContext(ChromeContext);
}

type GridLayout = {
  readonly visible: Layout;
  readonly reserved: readonly DashboardCell[];
  readonly unplacedSaved: readonly DashboardCell[];
};

type Offset = { readonly x: number; readonly y: number };

type Gesture = {
  readonly kind: "move" | "resize";
  readonly pointerId: number;
  readonly ref: string;
  readonly target: HTMLElement;
  readonly grab: { readonly col: number; readonly row: number };
  readonly metrics: { readonly width: number; readonly unit: number; readonly gap: number };
  offset: Offset | null;
};

function placeGesture(
  { visible, reserved }: GridLayout,
  { kind, ref, grab, metrics }: Gesture,
  offset: Offset,
): Layout {
  const cell = visible[ref];
  if (cell === undefined) {
    return visible;
  }
  if (kind === "resize") {
    return resizeCard(visible, ref, sizeTo(cell, offset, metrics), reserved);
  }
  const { col, row } = cellAt(offset, metrics);
  return moveCard(visible, ref, { col: col - grab.col, row: row - grab.row }, reserved);
}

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
  enabled,
  say,
}: {
  readonly getLayout: () => GridLayout;
  readonly gridRef: RefObject<HTMLElement | null>;
  readonly layout: GridLayout;
  readonly commit: (next: Layout, current: GridLayout) => void;
  readonly enabled: boolean;
  readonly say: (message: string) => void;
}) {
  const [draft, setDraft] = useState<{
    readonly drag: Gesture;
    readonly offset: Offset | null;
  } | null>(null);
  const gesture = useRef<Gesture | null>(null);

  const clear = useCallback((g: Gesture) => {
    gesture.current = null;
    setDraft(null);
    if (g.target.hasPointerCapture(g.pointerId)) {
      g.target.releasePointerCapture(g.pointerId);
    }
  }, []);

  const ownerPresent = draft === null || layout.visible[draft.drag.ref] !== undefined;
  useLayoutEffect(() => {
    const g = gesture.current;
    if (g !== null && (!enabled || !ownerPresent)) {
      clear(g);
    }
  }, [clear, enabled, ownerPresent]);

  const begin = useCallback(
    (kind: Gesture["kind"], ref: string, e: PointerEvent<HTMLElement>) => {
      const grid = gridRef.current;
      if (!enabled || gesture.current !== null || grid === null || e.button !== 0) {
        return;
      }
      const cell = getLayout().visible[ref];
      if (cell === undefined) {
        return;
      }
      const root = Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
      const metrics = {
        gap: GAP_REM * root,
        unit: ROW_UNIT_REM * root,
        width: grid.clientWidth,
      };
      const at = cellAt(offsetOf(e, grid), metrics);
      const g: Gesture = {
        grab: { col: at.col - cell.col, row: at.row - cell.row },
        kind,
        metrics,
        offset: null,
        pointerId: e.pointerId,
        ref,
        target: grid,
      };
      // The grid survives when React reorders the card wrappers under the pointer.
      grid.setPointerCapture(e.pointerId);
      gesture.current = g;
      setDraft({ drag: g, offset: null });
    },
    [enabled, getLayout, gridRef],
  );

  const move = useCallback((e: PointerEvent<HTMLElement>) => {
    const g = gesture.current;
    if (g !== null && g.target === e.currentTarget && g.pointerId === e.pointerId) {
      const offset = offsetOf(e, g.target);
      g.offset = offset;
      setDraft({ drag: g, offset });
    }
  }, []);

  const end = useCallback(
    (e: PointerEvent<HTMLElement>) => {
      const g = gesture.current;
      if (
        g === null ||
        g.target !== e.currentTarget ||
        g.pointerId !== e.pointerId ||
        (e.type === "lostpointercapture" && e.target !== g.target)
      ) {
        return;
      }
      clear(g);
      if (e.type === "pointerup" && g.offset !== null) {
        const current = getLayout();
        const next = placeGesture(current, g, g.offset);
        if (next !== current.visible) {
          commit(next, current);
        }
      }
    },
    [clear, commit, getLayout],
  );

  const keyed = useCallback(
    (ref: string, e: KeyboardEvent<HTMLElement>) => {
      if (!isArrow(e.key)) {
        return;
      }
      e.preventDefault();
      const current = getLayout();
      const { visible, reserved } = current;
      const next = keyCard(visible, ref, e.key, { reserved, resize: e.shiftKey });
      const cell = next[ref];
      if (next !== visible && cell !== undefined) {
        commit(next, current);
        say(`column ${cell.col + 1}, row ${cell.row + 1}, ${cell.w} by ${cell.h} cells`);
      }
    },
    [commit, getLayout, say],
  );

  const chromeOf = (ref: string, cell: Cell): CardChrome => ({
    cell,
    dragging: draft?.drag.ref === ref,
    onGripKeyDown: (e) => keyed(ref, e),
    onHeadPointerDown: (e) => {
      if (!isOwnControl(e.target)) {
        begin("move", ref, e);
      }
    },
    onResizePointerDown: (e) => begin("resize", ref, e),
  });

  const shown =
    draft?.offset != null && enabled && ownerPresent
      ? placeGesture(layout, draft.drag, draft.offset)
      : layout.visible;
  return { chromeOf, end, move, shown };
}
