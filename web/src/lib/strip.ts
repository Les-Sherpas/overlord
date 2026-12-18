/**
 * One cell of the footer strip: the strip's whole height, one line ending in an ellipsis, a hover fill. With the strip's
 * own `px-2` its `px-2` puts the first cell's words 16px in, on the heads' inset.
 */
export const STRIP_CELL =
  "flex h-full min-w-0 items-center gap-1.5 whitespace-nowrap px-2 outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset";

/** The same parts on a phone, stacked as rows at the foot of the rail's sheet: a finger's height, the rail's own fill. */
export const SHEET_ROW =
  "flex h-11 w-full min-w-0 items-center gap-2 rounded-md px-2 text-left text-sm text-sidebar-foreground outline-none hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-2 focus-visible:ring-sidebar-ring [&>svg]:size-4 [&>svg]:shrink-0";
