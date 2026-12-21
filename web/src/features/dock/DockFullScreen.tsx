import { Maximize2Icon, Minimize2Icon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { useDock } from "./DockProvider";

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
      aria-label={full ? "Side view" : "Full screen"}
      onClick={() => dock.setFull(!full)}
      size="dense"
      iconOnly
      title={full ? "Side view" : "Full screen"}
      variant="outline"
    >
      {full ? <Minimize2Icon aria-hidden="true" /> : <Maximize2Icon aria-hidden="true" />}
    </Button>
  );
}
