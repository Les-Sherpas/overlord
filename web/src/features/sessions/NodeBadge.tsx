import type { SessionNode } from "@overlord/api/client/types.gen";
import { nodeView } from "@overlord/core/node/sessionNode";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { cn } from "cn";
import { ServerIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { sessionsText } from "./sessions.i18n";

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
    <Badge
      className={cn("max-w-full", className)}
      data-slot="node-badge"
      data-state={view.state}
      title={view.line}
      variant="outline"
    >
      <ServerIcon aria-hidden="true" />
      <span className="truncate">
        <span className="sr-only">{sessionsText("runsOnNode")}</span>
        {view.badge}
      </span>
      {view.stateWord === null ? null : (
        <span className="shrink-0 border-border border-l pl-1">{view.stateWord}</span>
      )}
    </Badge>
  );
}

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
