/**
 * How a dropdown (a menu, a select) draws on a phone: not hanging off its trigger, where a finger covers it and a long
 * list runs off the screen, but as a sheet risen from the bottom edge, within a thumb's reach, its rows as wide as the
 * screen. The positioner is anchored to a zero-height line along the bottom of the visual viewport and the popup sits
 * on top of it; a backdrop dims the page and closes the sheet on a tap.
 */

/** The bottom edge of what the phone shows, so an open keyboard or a browser bar never hides the sheet. */
function bottomEdge() {
  return {
    getBoundingClientRect: () => {
      const view = globalThis.visualViewport;
      const width = view?.width ?? globalThis.innerWidth;
      const height = (view?.offsetTop ?? 0) + (view?.height ?? globalThis.innerHeight);
      return DOMRect.fromRect({ height: 0, width, x: 0, y: height });
    },
  };
}

/** The positioner's props on a phone: on top of the bottom edge, full width, no gap and no padding from the edges. */
export const SHEET_POSITION = {
  align: "center",
  alignOffset: 0,
  anchor: bottomEdge,
  collisionPadding: 0,
  positionMethod: "fixed",
  side: "top",
  sideOffset: 0,
} as const;

/** The popup as a sheet; applied after a caller's classes, so a menu's own width or height cap gives way to it. */
export const SHEET_POPUP =
  "w-screen min-w-0 max-w-none max-h-[85dvh] rounded-none rounded-t-2xl border-t border-border p-2 pb-[calc(0.5rem+env(safe-area-inset-bottom))] shadow-2xl ring-0";

/** The dimmed page behind the sheet, the same as a dialog's; a submenu's sheet dims the menu sheet under it in turn. */
export const SHEET_BACKDROP =
  "fixed inset-0 z-overlay bg-foreground/40 transition-opacity duration-150 dark:bg-black/60 data-ending-style:opacity-0 data-starting-style:opacity-0";

/** A row a finger hits: 44px, body-size words, room on both sides. Spread on every menu, select and combobox item. */
export const TOUCH_ROW = "pointer-coarse:min-h-11 pointer-coarse:gap-3 pointer-coarse:text-base";
