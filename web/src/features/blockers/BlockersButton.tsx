import { blockersLabel, worstTone } from "@overlord/core/blockers/blockers";
import { useBlockers } from "@overlord/core/blockers/useBlockers";
import { OctagonAlertIcon } from "lucide-react";
import { HeaderIconButton } from "@/components/molecules/HeaderIconButton";
import { useDockOrNull } from "@/features/dock/DockProvider";

/**
 * The page head's Blockers button, drawn by `PageHeader` beside Questions: what holds the workspace's tasks (a task
 * waiting on another, a wait, a park, a refusing rule, a broken agent or infrastructure). The count is drawn in the worst
 * open tone, red then amber then blue; with none open nothing is drawn. It toggles the dock's Blockers tab, where the
 * entries are cleared.
 */
export function BlockersButton() {
  const dock = useDockOrNull();
  return dock === null ? null : <BlockersToggle project={dock.project} />;
}

function BlockersToggle({ project }: { readonly project: string }) {
  const dock = useDockOrNull();
  const blockers = useBlockers(project);
  const count = blockers?.length ?? 0;
  if (dock === null || blockers === null) {
    return null;
  }
  const showing = dock.visible && dock.active === "blockers";
  // Open on its tab with nothing left to clear, the button stays so a second press can still close the tab.
  if (count === 0 && !showing) {
    return null;
  }
  return (
    <HeaderIconButton
      aria-pressed={showing}
      count={count}
      icon={<OctagonAlertIcon aria-hidden="true" />}
      label={blockersLabel(count)}
      onClick={() => dock.readers.toggle("blockers")}
      tone={worstTone(blockers) ?? "info"}
      tooltip="Blockers"
    />
  );
}
