import type { SessionNode } from "@overlord/api/client/types.gen";
import { nodeView } from "@overlord/core/node/sessionNode";
import { ServerIcon } from "lucide-react";

/** The ticket panel's node status line: where its session runs and every fact of that node, its last load included. */
export function NodeLine({ node, now }: { readonly node: SessionNode; readonly now: number }) {
  return (
    <p
      className="inline-flex items-start gap-1.5 text-muted-foreground text-xs [overflow-wrap:anywhere]"
      data-slot="ticket-node"
    >
      <ServerIcon aria-hidden="true" className="mt-px size-3.5 shrink-0" />
      {nodeView(node, now).line}
    </p>
  );
}
