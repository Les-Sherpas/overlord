/**
 * Where the dashboard's cards sit: a grid of `COLUMNS` columns and as many rows as the cards need, each card one
 * `Cell` in whole cells, keyed by its ref. Pure functions: the page holds a layout, these say what a drag, a resize,
 * a key press or a stored layout that overlaps turns it into. Pinned by `layout.test.ts`.
 */

export const COLUMNS = 2;
export const MAX_ROWS_TALL = 24;
export const MAX_ROW = 999;
/** The dock narrower than this (CSS px at the root font size) shows one column, in `stackOrder`. */
export const COLLAPSE_BELOW_REM = 28;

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

/** The first cell, scanning rows then columns, where a `w`×`h` card fits among `taken`. */
export function firstFree(size: Size, taken: readonly Cell[]): Cell {
  const w = clamp(size.w, 1, COLUMNS);
  for (let row = 0; ; row++) {
    for (let col = 0; col + w <= COLUMNS; col++) {
      const cell = { col, h: size.h, row, w };
      if (isFree(cell, taken)) {
        return cell;
      }
    }
  }
}

const byPlace = (a: Cell, b: Cell) => a.row - b.row || a.col - b.col;

/**
 * The layout to draw for `refs` (the cards now, in their default order) given what was `stored`: a stored card keeps
 * its cell unless an earlier one (by row, then column) already holds it; every other card (new, or pushed out by an
 * overlap) lands in the first free cell at its `defaults` size; a stored ref no card has is dropped, freeing its cell.
 */
export function repair(
  stored: Layout,
  refs: readonly string[],
  defaults: (ref: string) => Size,
): Layout {
  const live = new Set(refs);
  const kept: Record<string, Cell> = {};
  const taken: Cell[] = [];
  const known = Object.entries(stored)
    .filter(([ref]) => live.has(ref))
    .map(([ref, cell]) => [ref, inGrid(cell)] as const)
    .sort(([, a], [, b]) => byPlace(a, b));
  for (const [ref, cell] of known) {
    if (isFree(cell, taken)) {
      kept[ref] = cell;
      taken.push(cell);
    }
  }
  for (const ref of refs) {
    if (kept[ref] === undefined) {
      const cell = firstFree(defaults(ref), taken);
      kept[ref] = cell;
      taken.push(cell);
    }
  }
  return kept;
}

/**
 * `layout` with `ref` held at its cell: every card it now overlaps moves down to the first row that frees it, in
 * reading order, so a move never leaves two cards on one cell and never changes a card's column or size.
 */
function settle(layout: Layout, pinned: string): Layout {
  const pin = layout[pinned];
  if (pin === undefined) {
    return layout;
  }
  const out: Record<string, Cell> = { [pinned]: pin };
  const taken: Cell[] = [pin];
  const rest = Object.entries(layout)
    .filter(([ref]) => ref !== pinned)
    .sort(([, a], [, b]) => byPlace(a, b));
  for (const [ref, cell] of rest) {
    let moved = cell;
    while (!isFree(moved, taken)) {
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
): Layout {
  const cell = layout[ref];
  if (cell === undefined) {
    return layout;
  }
  const next = inGrid({ ...cell, col: to.col, row: to.row });
  return next.col === cell.col && next.row === cell.row
    ? layout
    : settle({ ...layout, [ref]: next }, ref);
}

/** `ref` resized to `w`×`h` cells, its top-left kept (it slides left to fit two columns); what it grows into moves down. */
export function resizeCard(layout: Layout, ref: string, to: Size): Layout {
  const cell = layout[ref];
  if (cell === undefined) {
    return layout;
  }
  const next = inGrid({ ...cell, h: to.h, w: to.w });
  return next.w === cell.w && next.h === cell.h && next.col === cell.col
    ? layout
    : settle({ ...layout, [ref]: next }, ref);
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

/** What one arrow key does to `ref`: it moves a cell, or with `resize` (shift) grows or shrinks a cell. */
export function keyCard(layout: Layout, ref: string, key: Arrow, resize: boolean): Layout {
  const cell = layout[ref];
  if (cell === undefined) {
    return layout;
  }
  const { dx, dy } = STEP[key];
  return resize
    ? resizeCard(layout, ref, { h: cell.h + dy, w: cell.w + dx })
    : moveCard(layout, ref, { col: cell.col + dx, row: cell.row + dy });
}

/** The refs in reading order (row, then column): what one column shows, top to bottom. */
export function stackOrder(layout: Layout): string[] {
  return Object.entries(layout)
    .sort(([, a], [, b]) => byPlace(a, b))
    .map(([ref]) => ref);
}

/** Whether a dock `widthPx` wide, at `rootFontPx`, is too narrow for two columns. */
export function collapsed(widthPx: number, rootFontPx: number): boolean {
  return widthPx < COLLAPSE_BELOW_REM * rootFontPx;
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
