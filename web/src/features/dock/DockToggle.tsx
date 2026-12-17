import { PanelRightOpenIcon } from "lucide-react";
import { useRef } from "react";
import { Button } from "@/components/ui/button";
import { useDock, useDockOrNull, useFocusRequest } from "./DockProvider";
import { dockText } from "./dock.i18n";
import { DOCK_SHORTCUT } from "./shortcut";

/**
 * The page head's dock button, drawn by `PageHeader` at its outer edge on every page while the column is folded, and
 * always where the dock is a sheet (behind the open sheet, so closing it hands the focus back here): the icon alone. It
 * reopens the dock on the tab it last showed, so it names no tab. Nothing outside the shell has a dock, so nothing is
 * drawn there.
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
  return (
    <Button
      aria-label={dockText("showPanel")}
      className="shrink-0 animate-in text-muted-foreground duration-(--motion-duration) ease-out fade-in-0"
      onClick={dock.show}
      ref={ref}
      size="icon-header"
      title={dockText("showPanelShortcut", { shortcut: DOCK_SHORTCUT })}
      variant="outline"
    >
      <PanelRightOpenIcon aria-hidden="true" />
    </Button>
  );
}
