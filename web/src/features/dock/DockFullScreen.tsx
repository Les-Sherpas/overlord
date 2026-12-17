import { Maximize2Icon, Minimize2Icon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useDock } from "./DockProvider";
import { dockText } from "./dock.i18n";

/**
 * Full screen for a tab that fills the page (Files, Artifacts), drawn by that tab in its second row's actions: the dock
 * covers the page column and the rail stays; pressed again, Side view. Nothing in a sheet, which already is the focus.
 */
export function DockFullScreen() {
  const dock = useDock();
  const full = dock.state.full;
  if (dock.mode === "sheet") {
    return null;
  }
  return (
    <Button
      aria-label={dockText(full ? "sideView" : "fullScreen")}
      onClick={() => dock.setFull(!full)}
      size="icon-sm"
      title={dockText(full ? "sideView" : "fullScreen")}
      variant="outline"
    >
      {full ? <Minimize2Icon aria-hidden="true" /> : <Maximize2Icon aria-hidden="true" />}
    </Button>
  );
}
