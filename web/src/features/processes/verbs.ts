import type { ProcessEntry } from "@overlord/api/client/types.gen";
import { useCancelEntry, useForceEntry, useUntrackEntry } from "@overlord/api/processes/query";
import { postFailure, postNotice } from "@/features/notify/notify";

/**
 * What the queue says of a verb: a receipt on success, naming the verb over the entry's command (the whole command is
 * kept under Details in the centre), and a failure under `failed` with the reason. `verb` is said on the entry's
 * command, `failed` is the failure's title.
 */
function notices(verb: string, failed: string) {
  return {
    onDone: (entry: ProcessEntry) =>
      void postNotice({
        area: "Processes",
        body: entry.command,
        details: entry.command,
        key: `process:${verb}:${entry.command}`,
        kind: "success",
        mono: true,
        title: verb,
      }),
    onError: (reason: string) => void postFailure(failed, reason, { area: "Processes" }),
  };
}

/** Cancel one entry, and say how it went. */
export function useCancelProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useCancelEntry(project, notices("Cancelled", "Couldn't cancel"));
}

/** Run one waiting entry now, past the pool's pricing, and say how it went. */
export function useForceProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useForceEntry(project, notices("Running", "Couldn't run it"));
}

/** Stop tracking one entry: free its slot without killing it; say how it went. */
export function useUntrackProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useUntrackEntry(project, notices("Stopped tracking", "Couldn't untrack"));
}
