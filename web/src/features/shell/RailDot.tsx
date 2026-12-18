import type { MainState } from "@overlord/core/shell/mainState";
import { StatusDot } from "@/components/atoms/StatusDot";

/** The main session's state as a dot on a surface: the rail's home icon and the phone's tab bar draw it. */
export const MAIN_DOT: Record<
  MainState["tone"],
  { tone: "destructive" | "muted" | "ok"; pulse: boolean }
> = {
  down: { pulse: false, tone: "destructive" },
  idle: { pulse: false, tone: "muted" },
  working: { pulse: true, tone: "ok" },
};

/**
 * The state dot on a rail item's icon: 8px on the icon's lower-right corner, ringed in the surface under it so it reads
 * against any fill; on the current page the ring follows the item's accent fill.
 */
export function RailDot({ tone }: { readonly tone: MainState["tone"] }) {
  return (
    <StatusDot
      {...MAIN_DOT[tone]}
      className="absolute -right-1 -bottom-1 ring-1 ring-sidebar group-data-active/menu-button:ring-sidebar-accent"
    />
  );
}
