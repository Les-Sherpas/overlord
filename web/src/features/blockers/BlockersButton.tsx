import { snapshotQuery } from "@overlord/api/snapshot";
import { blockersLabel, worstTone } from "@overlord/core/blockers/blockers";
import { useBlockers } from "@overlord/core/blockers/useBlockers";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { OctagonAlertIcon } from "lucide-react";
import { useState } from "react";
import { HeaderMenuButton } from "@/components/organisms/HeaderMenuButton";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { BlockersList } from "./BlockersList";

/**
 * The page head's Blockers button, drawn by `PageHeader` beside Questions: what holds the workspace's tasks (a task
 * waiting on another, a wait, a park, a refusing rule, a broken agent or infrastructure). The count is drawn in the worst
 * open tone, red then amber then blue; with none open nothing is drawn. It opens the list the entries are cleared from,
 * a dropdown under it, a sheet from the bottom edge on a phone.
 */
export function BlockersButton() {
  const dock = useDockOrNull();
  return dock === null ? null : <BlockersMenu project={dock.project} />;
}

function BlockersMenu({ project }: { readonly project: string }) {
  const router = useRouter();
  const now = useNowEvery(AGE_STEP_MS);
  const blockers = useBlockers(project);
  const panel = useQuery(snapshotQuery(project)).data;
  const [open, setOpen] = useState(false);
  const count = blockers?.length ?? 0;
  if (blockers === null || panel === undefined) {
    return null;
  }
  const tone = worstTone(blockers) ?? "info";
  return (
    <WorkspacePage
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={panel.vocab}
    >
      <HeaderMenuButton
        count={count}
        hidden={count === 0}
        icon={<OctagonAlertIcon aria-hidden="true" />}
        label={blockersLabel(count)}
        onOpenChange={setOpen}
        open={open}
        title="Blockers"
        tone={tone}
      >
        <BlockersList
          blockers={blockers}
          main={panel.table.workspace.main ?? null}
          now={now}
          project={project}
        />
      </HeaderMenuButton>
    </WorkspacePage>
  );
}
