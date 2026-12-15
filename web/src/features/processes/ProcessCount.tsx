import { processesQuery } from "@overlord/api/processes/query";
import { queueSummary } from "@overlord/core/processes/queue";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { cn } from "cn";
import { CpuIcon } from "lucide-react";
import { SHEET_ROW, STRIP_CELL } from "@/components/page/strip";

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
    <Link
      className={cn(variant === "strip" ? cn(STRIP_CELL, "shrink-0") : SHEET_ROW, "tabular-nums")}
      search={{ project }}
      title={said}
      to="/processes"
    >
      <CpuIcon aria-hidden="true" className={variant === "strip" ? "size-3.5" : undefined} />
      <span className="truncate">{said}</span>
    </Link>
  );
}
