/**
 * What a row panel shares: a panel's fact row, the focus that follows a panel and the keys
 * that step through rows. A row's panel itself is a tab of the right dock (`ItemSlot`); nothing here draws a column.
 */

import { stepTarget } from "@overlord/core/table/panelSteps";
import { type RefObject, useEffect, useRef } from "react";
import type { DockSheet } from "@/features/dock/dockSheet";
import { usePageKeys } from "@/lib/keys";

/**
 * Focus follows the panel (the row `shown` while `drawn`): it takes focus as a row opens, and hands it back to its
 * invoker or the row's link as it closes (to `fallback` if neither is available), but only from the panel: the table
 * stays live beside it, and focus the user moved there stays where it is. Closing the dock's sheet (Close, Escape, or
 * the backdrop) restores focus too, though the row stays selected.
 */
export function usePanelFocus({
  shown,
  drawn,
  hrefOf,
  returnTo,
  fallback,
  sheet,
}: {
  shown: string | null;
  drawn: boolean;
  hrefOf: (key: string) => string;
  /** The exact invoker or its replacement; undefined uses the row link, null goes straight to the fallback. */
  returnTo?: (key: string) => HTMLElement | null | undefined;
  fallback: RefObject<HTMLElement | null>;
  sheet: DockSheet;
}): RefObject<HTMLElement | null> {
  const panel = useRef<HTMLElement | null>(null);
  const was = useRef<string | null>(null);
  const sheetShut = sheet.shut;
  const onScreen = drawn && !sheetShut;
  useEffect(() => {
    const before = was.current;
    was.current = onScreen ? shown : null;
    const at = document.activeElement;
    // Focus is nowhere (on the body) once the element holding it, the panel, was just removed; a closing sheet still
    // holds it a moment, while it slides out.
    const unfocused = at === null || at === document.body || (sheetShut && sheet.holds(at));
    if (onScreen && shown !== before) {
      panel.current?.focus();
    } else if (!onScreen && before !== null && unfocused) {
      let target = returnTo?.(before);
      if (target === undefined) {
        const href = hrefOf(before);
        // The sheet shut over a row that stays selected: its link is the current one.
        for (const link of document.querySelectorAll<HTMLAnchorElement>("a[data-primary]")) {
          if (link.getAttribute("href") !== href) continue;
          target ??= link;
          if (link.getAttribute("aria-current") === "true") {
            target = link;
            break;
          }
        }
      }
      (target ?? fallback.current)?.focus();
    }
  }, [shown, onScreen, sheetShut, sheet, hrefOf, returnTo, fallback]);
  return panel;
}

/**
 * While a row's panel is open, `j` opens the next row on screen and `k` the one before (from a row the table no longer
 * draws, the first and the last), under `pageKey`'s rules: shortcuts on, not while typing or under a dialog or menu.
 * The arrows stay the panel's scroll.
 */
export function usePanelSteps(
  shown: string | null,
  order: readonly string[],
  show: (key: string) => void,
): void {
  usePageKeys(["j", "k"], (event) => {
    const next = stepTarget(shown, order, event.key);
    if (next !== undefined) {
      event.preventDefault();
      show(next);
    }
  });
}
