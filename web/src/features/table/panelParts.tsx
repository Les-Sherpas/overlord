/**
 * What a row panel shares: a panel's fact row, the focus that follows a panel and the keys
 * that step through rows. A row's panel itself is a tab of the right dock (`ItemSlot`); nothing here draws a column.
 */

import { stepTarget } from "@overlord/core/table/panelSteps";
import { type ReactNode, type RefObject, useEffect, useRef } from "react";
import type { DockSheet } from "@/features/dock/dockSheet";
import { usePageKeys } from "@/lib/keys";

/** One fact of a panel's `dl` grid: its label, then what it says. */
export function Fact({
  label,
  children,
}: {
  readonly label: string;
  readonly children: ReactNode;
}) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 text-pretty [overflow-wrap:anywhere]">{children}</dd>
    </>
  );
}

/**
 * Focus follows the panel (the row `shown` while `drawn`): it takes focus as a row opens, and hands it back to that row's
 * link (`hrefOf`) as it closes (to `fallback`, the page's heading, when the row left the table with it), but only from
 * the panel: the table stays live
 * beside it, and focus the user moved there (the search box) stays where it is. The dock's sheet closed over the panel
 * (`sheet`: a phone's Close, Escape, the backdrop) closes it too, though the row stays selected: the focus, still in the
 * closing sheet, goes back to the row that opened it.
 */
export function usePanelFocus({
  shown,
  drawn,
  hrefOf,
  fallback,
  sheet,
}: {
  shown: string | null;
  drawn: boolean;
  hrefOf: (key: string) => string;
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
      const href = hrefOf(before);
      const links = [...document.querySelectorAll<HTMLAnchorElement>("a[data-primary]")].filter(
        (a) => a.getAttribute("href") === href,
      );
      // The sheet shut over a row that stays selected: its link is the current one.
      const link = links.find((a) => a.getAttribute("aria-current") === "true") ?? links[0];
      (link ?? fallback.current)?.focus();
    }
  }, [shown, onScreen, sheetShut, sheet, hrefOf, fallback]);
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
