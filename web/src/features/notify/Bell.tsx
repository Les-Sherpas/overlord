import { useNeeds } from "@overlord/core/home/useNeeds";
import { bellOf } from "@overlord/core/notify/centre";
import { cn } from "cn";
import { BellIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { SidebarMenuButton } from "@/components/ui/sidebar";
import { type DockApi, useDockOrNull } from "@/features/dock/DockProvider";
import { useNotifications } from "@/lib/notify";
import { notifyUiText } from "./notify.i18n";

/** The shortcut that opens and closes the centre. */
const CENTRE_SHORTCUT = "Alt+N";

/** Opens the centre as the dock's tab, or closes the tab when it is the one showing. */
export function toggleCentre(dock: DockApi): void {
  if (dock.visible && dock.active === "notifications") {
    dock.closeNotifications();
  } else {
    dock.openNotifications();
  }
}

/** The bell's state: its exact count (9+ beyond), whether a decision waits, and its accessible name. */
function useBell(project: string) {
  const state = useNotifications();
  const asks = useNeeds(project)?.needs.asks.length ?? 0;
  const { count, needsYou } = bellOf(state.entries, asks);
  const label =
    count === 0
      ? notifyUiText("notifications")
      : notifyUiText(needsYou ? "notificationsCountNeedsYou" : "notificationsCount", { n: count });
  return { arrivals: state.arrivals, count, label, needsYou };
}

function Badge({
  count,
  needsYou,
  ring,
}: {
  readonly count: number;
  readonly needsYou: boolean;
  readonly ring: string;
}) {
  return count === 0 ? null : (
    <span
      aria-hidden="true"
      className={cn(
        "absolute -top-1.5 -right-2 h-4 min-w-4 rounded-full px-1 text-center text-2xs leading-4 font-bold tabular-nums ring-2",
        needsYou ? "bg-purple text-card" : "bg-primary text-primary-foreground",
        ring,
      )}
    >
      {count > 9 ? "9+" : count}
    </span>
  );
}

/**
 * The bell, in the rail at the desk (`rail`) and in a phone's page header (`header`): its exact count, purple when
 * a decision waits; it tilts once when something arrives quietly. It opens and closes the notification centre, the
 * dock's tab. Outside the shell there is no dock and no bell.
 */
export function NotifyBell({ variant }: { readonly variant: "rail" | "header" }) {
  const dock = useDockOrNull();
  return dock === null || !dock.enabled ? null : <Bell dock={dock} variant={variant} />;
}

function Bell({ dock, variant }: { readonly dock: DockApi; readonly variant: "rail" | "header" }) {
  const bell = useBell(dock.project);
  const ring = variant === "rail" ? "ring-sidebar" : "ring-card";
  const open = dock.visible && dock.active === "notifications";
  const icon = (
    // Remounted by each quiet arrival, so the tilt plays once more; never on the first draw.
    <span
      className={cn("relative flex", bell.arrivals > 0 && "animate-notify-tilt")}
      key={bell.arrivals}
    >
      <BellIcon aria-hidden="true" className="size-4" />
      <Badge count={bell.count} needsYou={bell.needsYou} ring={ring} />
    </span>
  );
  return variant === "rail" ? (
    <SidebarMenuButton
      aria-keyshortcuts={CENTRE_SHORTCUT}
      aria-label={bell.label}
      aria-pressed={open}
      isActive={open}
      onClick={() => toggleCentre(dock)}
      tooltip={`${bell.label} (${CENTRE_SHORTCUT})`}
    >
      {icon}
      <span>{notifyUiText("notifications")}</span>
    </SidebarMenuButton>
  ) : (
    <Button
      aria-keyshortcuts={CENTRE_SHORTCUT}
      aria-label={bell.label}
      aria-pressed={open}
      className="shrink-0 text-muted-foreground"
      onClick={() => toggleCentre(dock)}
      size="icon-header"
      variant="ghost"
    >
      {icon}
    </Button>
  );
}
