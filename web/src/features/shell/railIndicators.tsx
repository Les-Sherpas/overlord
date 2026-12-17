/**
 * The rail's indicators, drawn one way on every item: the state dot on an item's icon and the count beside its word.
 * Folded to the icon rail an item shows its icon alone (the home's dot aside): no number on any icon; the counts are in
 * the item's tooltip and its accessible name.
 */

import type { MainState } from "@overlord/core/shell/mainState";
import { cn } from "cn";
import { Count } from "@/components/ui/count";
import { useSidebar } from "@/components/ui/sidebar";

/** The main session's state as a dot on a surface: the rail's home icon and the phone's tab bar draw it. */
export const DOT: Record<MainState["tone"], string> = {
  down: "bg-destructive-core",
  idle: "bg-subtle-foreground",
  working: "animate-pulse bg-ok-core motion-reduce:animate-none",
};

/** A pill's tone: the sessions needing attention, or the asks waiting on the user. */
type PillTone = "danger" | "warn";

/** A tone's pill: the fill, border and digits of its triplet. */
const PILL: Readonly<Record<PillTone, string>> = {
  danger: "border-destructive-border bg-destructive-soft text-destructive",
  warn: "border-warn-border bg-warn-soft text-warn",
};

/**
 * The state dot on an item's icon: 8px on the icon's lower-right corner, ringed in the surface under it so it reads
 * against any fill; on the current page the ring follows the item's accent fill.
 */
export function RailDot({ tone }: { readonly tone: MainState["tone"] }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "absolute -right-1 -bottom-1 size-2 rounded-full ring-1 ring-sidebar group-data-active/menu-button:ring-sidebar-accent",
        DOT[tone],
      )}
    />
  );
}

/**
 * An item's counts at its end: a neutral count in muted digits, then a pill (the danger one for the sessions needing
 * attention, the warn one for the asks waiting on the user), each only above zero. `words`, when given, is what a reader
 * hears instead of the digits. Folded to the icon rail nothing is drawn: the digits stay for a screen reader only, so
 * the item's name says the same thing in both modes.
 */
export function RailLinkCounts({
  alarm = 0,
  count,
  pill = "danger",
  words = null,
}: {
  /** The pill's count: sessions needing attention (danger) or asks (warn). */
  readonly alarm?: number;
  /** The neutral count, in muted digits; null or 0 draws nothing. */
  readonly count?: number | null;
  readonly pill?: PillTone;
  readonly words?: string | null;
}) {
  const { isMobile, state } = useSidebar();
  const folded = state === "collapsed" && !isMobile;
  const value = count ?? 0;
  return (
    <>
      {value === 0 && alarm === 0 ? null : (
        <span
          // i18n-ignore: an ARIA token
          aria-hidden={words === null ? undefined : "true"}
          className={
            folded ? "sr-only" : "ml-auto flex shrink-0 items-center gap-1.5 text-xs tabular-nums"
          }
          data-rail-count=""
        >
          {value === 0 ? null : <Count className="text-muted-foreground" value={value} />}
          {alarm === 0 ? null : (
            <span
              className={cn(
                "rounded-sm border px-1.5 leading-4 font-medium tabular-nums",
                PILL[pill],
              )}
            >
              <Count value={alarm} />
            </span>
          )}
        </span>
      )}
      {words === null ? null : <span className="sr-only">, {words}</span>}
    </>
  );
}
