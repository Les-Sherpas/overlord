import type { MouseEvent } from "react";

/** A link the app follows itself: its `href` for the browser (a new tab, a copied URL), `follow` for a plain click. */
export type InAppLink = { readonly href: string; readonly follow: () => void };

/** A plain click calls `follow` in the app; a modified or middle click is left to the browser (a new tab). */
export function followInApp(event: MouseEvent<HTMLAnchorElement>, follow: () => void): void {
  if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
    return;
  }
  event.preventDefault();
  follow();
}
