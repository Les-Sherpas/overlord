import { processesQuery } from "@overlord/api/processes/query";
import { queueSummary } from "@overlord/core/processes/queue";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CpuIcon } from "lucide-react";
import { StripCell } from "@/components/atoms/StripCell";
import { Tip } from "@/components/atoms/Tooltip";

/**
 * The processing queue: `2 running · 3 queued`, or `no process running`, a link to the Processes page. A cell of the
 * footer strip (`strip`), or a row at the foot of a phone's rail sheet (`sheet`). Nothing while the queue is off, or
 * before the first read.
 */
export function ProcessCount({
  project,
  variant = "strip",
}: {
  readonly project: string;
  readonly variant?: "strip" | "sheet";
}) {
  const queue = useQuery(processesQuery(project)).data;
  if (queue === undefined || !queue.enabled) {
    return null;
  }
  const said = queueSummary(queue.entries);
  return (
    <Tip text={said}>
      <StripCell
        icon={CpuIcon}
        render={<Link search={{ project }} to="/processes" />}
        variant={variant}
      >
        <span className="truncate">{said}</span>
      </StripCell>
    </Tip>
  );
}
