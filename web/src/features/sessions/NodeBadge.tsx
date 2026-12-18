import type { SessionNode } from "@overlord/api/client/types.gen";
import { nodeView } from "@overlord/core/node/sessionNode";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { ServerIcon } from "lucide-react";
import { StateTag } from "@/components/molecules/StateTag";

/**
 * A node session's badge (decision D15), beside its title on a row and in its chat's head: the node's name, then
 * `node asleep` or `node revoked` while it does not answer, in the same neutral text, never a tone. The whole status
 * line, with its last load, is the badge's title and the ticket panel's `NodeLine`.
 */
export function NodeBadge({
  node,
  className,
}: {
  readonly node: SessionNode;
  readonly className?: string;
}) {
  const view = nodeView(node, useNowEvery(AGE_STEP_MS));
  return (
    <StateTag
      className={className}
      data-slot="node-badge"
      data-state={view.state}
      detail={view.stateWord}
      icon={ServerIcon}
      srPrefix="Runs on node "
      title={view.line}
      tone="outline"
      word={view.badge}
    />
  );
}
