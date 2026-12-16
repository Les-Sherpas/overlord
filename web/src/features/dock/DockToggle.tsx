import { useBriefWaiting } from "@overlord/core/brief/useBriefPanel";
import { cn } from "cn";
import { MessageCircleQuestionIcon, PanelRightOpenIcon } from "lucide-react";
import { useRef } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { useDock, useDockOrNull, useFocusRequest } from "./DockProvider";
import { DOCK_SHORTCUT } from "./shortcut";

/**
 * The page head's dock button, drawn by `PageHeader` at its outer edge on every page while the column is folded, and
 * always where the dock is a sheet (behind the open sheet, so closing it hands the focus back here): the icon, and the count of what waits in the Brief on the warn triplet while anything does. It reopens
 * the dock on the tab it last showed, so it names no tab. Nothing outside the shell has a dock, so nothing is drawn there.
 */
export function DockToggle() {
  const dock = useDockOrNull();
  return dock === null || !dock.enabled || (dock.mode === "column" && dock.visible) ? null : (
    <DockToggleButton />
  );
}

function DockToggleButton() {
  const dock = useDock();
  const ref = useRef<HTMLButtonElement>(null);
  useFocusRequest("toggle", () => ref.current?.focus());
  const asks = useBriefWaiting(dock.main, dock.project);
  const warn = asks.count > 0;
  return (
    <Button
      aria-label={warn ? `Show panel: ${asks.count} ${asks.label} waiting on you` : "Show panel"}
      className={cn(
        "ml-auto shrink-0 animate-in duration-(--motion-duration) ease-out fade-in-0",
        warn
          ? "border-warn-border bg-warn-soft text-warn hover:bg-warn-border/50 hover:text-warn max-md:px-2"
          : "text-muted-foreground max-md:w-header-control max-md:px-0",
      )}
      onClick={dock.show}
      ref={ref}
      size="header"
      title={`Show panel (${DOCK_SHORTCUT})`}
      variant="outline"
    >
      <PanelRightOpenIcon aria-hidden="true" className={warn ? "max-md:hidden" : undefined} />
      {warn ? (
        <>
          <MessageCircleQuestionIcon aria-hidden="true" className="md:hidden" />
          <Count value={asks.count} />
        </>
      ) : null}
    </Button>
  );
}
