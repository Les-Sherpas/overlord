/**
 * Where the dashboard's cards sit: a grid of `COLUMNS` columns and as many rows as the cards need, each card one
 * `Cell` in whole cells, keyed by its ref. Pure functions: the page holds a layout, these say what a drag, a resize,
 * a key press or a stored layout that overlaps turns it into. Pinned by `layout.test.ts`.
 */

export const COLUMNS = 2;
export const MAX_ROWS_TALL = 24;
export const MAX_ROW = 999;
/** The entry limit on overlordd's `DashboardLayout`, including cells that aren't drawn. */
export const MAX_SAVED_CARDS = 100;

export type Cell = {
  readonly col: number;
  readonly row: number;
  readonly w: number;
  readonly h: number;
};

export type Layout = Readonly<Record<string, Cell>>;

/** What a card is before the user placed or sized it: one column wide, `h` rows tall. */
export type Size = { readonly w: number; readonly h: number };

/** A plugin card's declared `size` as its default height in rows; the user's resize wins. */
const SIZE_ROWS: Readonly<Record<string, number>> = { l: 3, m: 2, s: 1 };

export function rowsOfSize(size: string | undefined): number {
  return SIZE_ROWS[size ?? "s"] ?? 1;
}

const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));

/** `cell` forced into the grid: whole numbers, 1..COLUMNS wide, at least one row, inside the columns. */
export function inGrid(cell: Cell): Cell {
  const w = clamp(Math.round(cell.w), 1, COLUMNS);
  return {
    col: clamp(Math.round(cell.col), 0, COLUMNS - w),
    h: clamp(Math.round(cell.h), 1, MAX_ROWS_TALL),
    row: clamp(Math.round(cell.row), 0, MAX_ROW),
    w,
  };
}

export function overlaps(a: Cell, b: Cell): boolean {
  return a.col < b.col + b.w && b.col < a.col + a.w && a.row < b.row + b.h && b.row < a.row + a.h;
}

function isFree(cell: Cell, taken: readonly Cell[]): boolean {
  return taken.every((other) => !overlaps(cell, other));
}

/** The first saveable cell, scanning rows then columns, or null when none fits. */
function firstFree(size: Size, taken: readonly Cell[]): Cell | null {
  const w = clamp(size.w, 1, COLUMNS);
  for (let row = 0; row <= MAX_ROW; row++) {
    for (let col = 0; col + w <= COLUMNS; col++) {
      const cell = { col, h: size.h, row, w };
      if (isFree(cell, taken)) {
        return cell;
      }
    }
  }
  return null;
}

const byPlace = (a: Cell, b: Cell) => a.row - b.row || a.col - b.col;

/**
 * The layout to draw for `refs` (the cards now, in their default order) given what was `stored`: a stored card keeps
 * its cell unless an earlier one (by row, then column) already holds it; every other card (new, or pushed out by an
 * overlap) lands in the first free saveable cell at its `defaults` size, or is reported as unplaced. Saved and
 * reserved cells count toward the entry limit even when they aren't drawn.
 */
export function repair(
  stored: Layout,
  refs: readonly string[],
  defaults: (ref: string) => Size,
  reserved: readonly Cell[] = [],
): { readonly visible: Layout; readonly unplaced: readonly string[] } {
  const live = new Set(refs);
  const visible: Record<string, Cell> = {};
  const unplaced: string[] = [];
  const taken = [...reserved];
  const known = Object.entries(stored)
    .filter(([ref]) => live.has(ref))
    .map(([ref, cell]) => [ref, inGrid(cell)] as const)
    .sort(([, a], [, b]) => byPlace(a, b));
  let newSlots = MAX_SAVED_CARDS - reserved.length - known.length;
  for (const [ref, cell] of known) {
    if (isFree(cell, taken)) {
      visible[ref] = cell;
      taken.push(cell);
    }
  }
  for (const ref of refs) {
    if (visible[ref] === undefined) {
      const saved = Object.hasOwn(stored, ref);
      const cell = saved || newSlots > 0 ? firstFree(defaults(ref), taken) : null;
      if (cell === null) {
        unplaced.push(ref);
      } else {
        visible[ref] = cell;
        taken.push(cell);
        if (!saved) {
          newSlots--;
        }
      }
    }
  }
  return { unplaced, visible };
}

/**
 * Hold the moved card at `pin` and push any displaced cards down in reading order. Neither the moved card nor
 * the displaced ones may take a reserved cell. Refuse an edit that cannot fit within the saved grid.
 */
function settle(layout: Layout, pinned: string, pin: Cell, reserved: readonly Cell[]): Layout {
  if (!isFree(pin, reserved)) {
    return layout;
  }
  const out: Record<string, Cell> = { [pinned]: pin };
  const taken = [pin, ...reserved];
  const rest = Object.entries(layout)
    .filter(([ref]) => ref !== pinned)
    .sort(([, a], [, b]) => byPlace(a, b));
  for (const [ref, cell] of rest) {
    let moved = cell;
    while (!isFree(moved, taken)) {
      if (moved.row >= MAX_ROW) {
        return layout;
      }
      moved = { ...moved, row: moved.row + 1 };
    }
    out[ref] = moved;
    taken.push(moved);
  }
  return out;
}

/** `ref` dropped with its top-left on `to`; what it lands on moves down. Unknown ref: `layout` itself. */
export function moveCard(
  layout: Layout,
  ref: string,
  to: { readonly col: number; readonly row: number },
  reserved: readonly Cell[] = [],
): Layout {
  const cell = layout[ref];
  if (cell === undefined) {
    return layout;
  }
  const next = inGrid({ ...cell, col: to.col, row: to.row });
  return next.col === cell.col && next.row === cell.row
    ? layout
    : settle(layout, ref, next, reserved);
}

/** `ref` resized to `w`×`h` cells, its top-left kept (it slides left to fit two columns); what it grows into moves down. */
export function resizeCard(
  layout: Layout,
  ref: string,
  to: Size,
  reserved: readonly Cell[] = [],
): Layout {
  const cell = layout[ref];
  if (cell === undefined) {
    return layout;
  }
  const next = inGrid({ ...cell, h: to.h, w: to.w });
  return next.w === cell.w && next.h === cell.h && next.col === cell.col
    ? layout
    : settle(layout, ref, next, reserved);
}

export type Arrow = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight";

const STEP: Readonly<Record<Arrow, { readonly dx: number; readonly dy: number }>> = {
  ArrowDown: { dx: 0, dy: 1 },
  ArrowLeft: { dx: -1, dy: 0 },
  ArrowRight: { dx: 1, dy: 0 },
  ArrowUp: { dx: 0, dy: -1 },
};

export function isArrow(key: string): key is Arrow {
  return key in STEP;
}

/** Arrows move to the next position clear of reservations; Shift+arrow grows or shrinks by one cell. */
export function keyCard(
  layout: Layout,
  ref: string,
  key: Arrow,
  {
    resize = false,
    reserved = [],
  }: { readonly resize?: boolean; readonly reserved?: readonly Cell[] } = {},
): Layout {
  const cell = layout[ref];
  if (cell === undefined) {
    return layout;
  }
  const { dx, dy } = STEP[key];
  if (resize) {
    return resizeCard(layout, ref, { h: cell.h + dy, w: cell.w + dx }, reserved);
  }
  if (dy === 0) {
    return moveCard(layout, ref, { col: cell.col + dx, row: cell.row }, reserved);
  }
  const pin = { ...cell, row: cell.row + dy };
  while (pin.row >= 0 && pin.row <= MAX_ROW) {
    const blocker = reserved.find((other) => overlaps(pin, other));
    if (blocker === undefined) {
      return settle(layout, ref, pin, reserved);
    }
    pin.row = dy > 0 ? blocker.row + blocker.h : blocker.row - pin.h;
  }
  return layout;
}

/** The refs in reading order (row, then column): what one column shows, top to bottom. */
export function stackOrder(layout: Layout): string[] {
  return Object.entries(layout)
    .sort(([, a], [, b]) => byPlace(a, b))
    .map(([ref]) => ref);
}

/** The cell the pointer is over, from its offset inside the grid's box and the cell and gap sizes, all in px. */
export function cellAt(
  offset: { readonly x: number; readonly y: number },
  grid: { readonly width: number; readonly unit: number; readonly gap: number },
): { readonly col: number; readonly row: number } {
  const colWidth = (grid.width - grid.gap * (COLUMNS - 1)) / COLUMNS;
  return {
    col: clamp(Math.floor(offset.x / (colWidth + grid.gap)), 0, COLUMNS - 1),
    row: clamp(Math.floor(offset.y / (grid.unit + grid.gap)), 0, MAX_ROW),
  };
}

/** The size, in cells, a card whose top-left is at `cell` has when its corner is dragged to `corner` (grid offsets). */
export function sizeTo(
  cell: Cell,
  corner: { readonly x: number; readonly y: number },
  grid: { readonly width: number; readonly unit: number; readonly gap: number },
): Size {
  const at = cellAt(corner, grid);
  return { h: at.row - cell.row + 1, w: at.col - cell.col + 1 };
}

export function sameLayout(a: Layout, b: Layout): boolean {
  const refs = Object.keys(a);
  return (
    refs.length === Object.keys(b).length &&
    refs.every((ref) => {
      const x = a[ref];
      const y = b[ref];
      return (
        x !== undefined &&
        y !== undefined &&
        x.col === y.col &&
        x.row === y.row &&
        x.w === y.w &&
        x.h === y.h
      );
    })
  );
}
