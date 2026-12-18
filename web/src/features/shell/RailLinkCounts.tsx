import { Badge } from "@/components/atoms/Badge";
import { Count } from "@/components/atoms/Count";
import { useSidebar } from "@/components/organisms/Sidebar";

/**
 * A rail item's counts at its end: a neutral count in muted digits, then a pill (the danger one for the sessions needing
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
  readonly pill?: "danger" | "warn";
  readonly words?: string | null;
}) {
  const { isMobile, state } = useSidebar();
  const folded = state === "collapsed" && !isMobile;
  const value = count ?? 0;
  return (
    <>
      {value === 0 && alarm === 0 ? null : (
        <span
          aria-hidden={words === null ? undefined : "true"}
          className={
            folded ? "sr-only" : "ml-auto flex shrink-0 items-center gap-1.5 text-xs tabular-nums"
          }
          data-rail-count=""
        >
          {value === 0 ? null : <Count className="text-muted-foreground" value={value} />}
          {alarm === 0 ? null : (
            <Badge
              className="h-4 text-xs tabular-nums"
              variant={pill === "danger" ? "destructive" : "warn"}
            >
              <Count value={alarm} />
            </Badge>
          )}
        </span>
      )}
      {words === null ? null : <span className="sr-only">, {words}</span>}
    </>
  );
}
