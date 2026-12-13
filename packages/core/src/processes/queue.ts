import type { Held, ProcessEntry } from "@overlord/api/client/types.gen";
import { spanShort } from "../time";

type QueueEntry = Pick<ProcessEntry, "running" | "service" | "untrackedBy">;

/**
 * The queue's entries counted as its surfaces say them: running (a tracked process, not a service), queued (waiting
 * for a slot), services, and untracked (a process the owner stopped counting: it runs outside the budget).
 */
export function queueCounts(entries: readonly QueueEntry[]): {
  readonly running: number;
  readonly queued: number;
  readonly services: number;
  readonly untracked: number;
} {
  return {
    queued: entries.filter((e) => !e.running && !e.service).length,
    running: entries.filter((e) => e.running && !e.service && e.untrackedBy === null).length,
    services: entries.filter((e) => e.service).length,
    untracked: entries.filter((e) => !e.service && e.untrackedBy !== null).length,
  };
}

/** The counts as one line: `2 running · 3 queued`, then services and uncounted runs when there are some; `no process running` when empty. */
export function queueSummary(entries: readonly QueueEntry[]): string {
  if (entries.length === 0) {
    return "no process running";
  }
  const { running, queued, services, untracked } = queueCounts(entries);
  return [
    `${running} running`,
    `${queued} queued`,
    ...(services > 0 ? [`${services} ${services === 1 ? "service" : "services"}`] : []),
    ...(untracked > 0 ? [`${untracked} uncounted`] : []),
  ].join(" · ");
}
