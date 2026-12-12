import type { ProcessEntry } from "@overlord/api/client/types.gen";

type QueueEntry = Pick<ProcessEntry, "running" | "service" | "untrackedBy">;

/**
 * The queue's entries counted as its surfaces say them: running (a tracked process, not a service), queued (waiting
 * for a slot), and long-running (a service, or a process no longer tracked, whatever it does now).
 */
export function queueCounts(entries: readonly QueueEntry[]): {
  readonly running: number;
  readonly queued: number;
  readonly longRunning: number;
} {
  return {
    longRunning: entries.filter((e) => e.service || e.untrackedBy !== null).length,
    queued: entries.filter((e) => !e.running && !e.service).length,
    running: entries.filter((e) => e.running && !e.service && e.untrackedBy === null).length,
  };
}

/** The counts as one line: `2 running · 3 queued`, a long-running tail when there is one; `no process running` when empty. */
export function queueSummary(entries: readonly QueueEntry[]): string {
  if (entries.length === 0) {
    return "no process running";
  }
  const { running, queued, longRunning } = queueCounts(entries);
  return `${running} running · ${queued} queued${longRunning > 0 ? ` · ${longRunning} long-running` : ""}`;
}
