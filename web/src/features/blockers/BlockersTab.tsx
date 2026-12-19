import type { BlockerJson } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { kindLabel } from "@overlord/core/blockers/blockers";
import { useBlockers } from "@overlord/core/blockers/useBlockers";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { useMemo } from "react";
import { useDock } from "@/features/dock/DockProvider";
import { type ReaderEntry, type ReaderGroup, ReaderPush } from "@/features/readers/ReaderPush";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { blockerReaderView } from "./BlockerReader";
import { BlockerRow } from "./BlockerRow";

/** One open card as the push frame lists it: the entry id is the card's own id (`B13`). */
type BlockerEntry = ReaderEntry & { readonly blocker: BlockerJson };

/** Every card is in the one group; its heading's count is the Blockers button's count. */
const GROUPS: readonly ReaderGroup[] = [{ heading: "Open", key: "open" }];

/** What the filter matches on: the kind, the task, the session, the sentence and the ID. */
function filterTextOf(blocker: BlockerJson): string {
  return [kindLabel(blocker), blocker.slug, blocker.session ?? "", blocker.prose, blocker.id]
    .join(" ")
    .toLowerCase();
}

/**
 * The Blockers dock tab's body: what holds the workspace's tasks, oldest first, as the push frame's list, one row each,
 * and the reader of one card at the dock's reading width (the kind, the full condition that clears it, the details, and
 * Clear, Allow once, the remedy, Open chat and Cite pinned at its foot). A card clears through the frame's Undo hold;
 * one a probe clears itself leaves the list as it does, the open reader saying so. Reads the dock's workspace and main
 * session; takes no props.
 */
export function BlockersTab() {
  const { main, project } = useDock();
  const router = useRouter();
  const now = useNowEvery(AGE_STEP_MS);
  const blockers = useBlockers(project);
  const panel = useQuery(snapshotQuery(project)).data;
  const entries = useMemo<readonly BlockerEntry[]>(
    () =>
      (blockers ?? []).map((blocker) => ({
        blocker,
        filterText: filterTextOf(blocker),
        group: "open",
        id: blocker.id,
      })),
    [blockers],
  );
  if (blockers === null || panel === undefined) {
    return null;
  }
  const context = { main, now, project };
  return (
    <WorkspacePage
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={panel.vocab}
    >
      <ReaderPush
        entries={entries}
        goneText={({ blocker }) => `${blocker.id} is cleared: ${blocker.prose}`}
        groups={GROUPS}
        headline={`${entries.length} open`}
        noun="Blocker"
        renderReader={({ blocker }, controls) => blockerReaderView(blocker, controls, context)}
        renderRow={({ blocker }) => <BlockerRow blocker={blocker} now={now} />}
        tab="blockers"
        title="Blockers"
      />
    </WorkspacePage>
  );
}
