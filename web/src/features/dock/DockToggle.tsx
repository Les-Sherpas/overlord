import { PanelRightOpenIcon } from "lucide-react";
import { useRef } from "react";
import { HeaderIconButton } from "@/components/molecules/HeaderIconButton";
import { useDock, useDockOrNull, useFocusRequest } from "./DockProvider";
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
    <HeaderIconButton
      className="animate-in duration-(--motion-duration) ease-out fade-in-0"
      icon={<PanelRightOpenIcon aria-hidden="true" />}
      label="Show panel"
      onClick={dock.show}
      ref={ref}
      tooltip={`Show panel (${DOCK_SHORTCUT})`}
    />
  );
}
