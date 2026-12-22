import type { ProcessEntry } from "@overlord/api/client/types.gen";
import {
  useCancelEntry,
  useForceEntry,
  useRemoveQueuedEntry,
  useUntrackEntry,
} from "@overlord/api/processes/query";
import { postFailure, postNotice } from "@/lib/notify";

/**
 * What the queue says of a verb: a receipt on success, naming the verb over the entry's command (the whole command is
 * kept under Details in the centre), and a failure under `failed` with the reason. `verb` (or its answer for the entry) is said on the entry's
 * command, `failed` is the failure's title.
 */
function notices(verb: string | ((entry: ProcessEntry) => string), failed: string) {
  return {
    onDone: (entry: ProcessEntry) => {
      const title = typeof verb === "string" ? verb : verb(entry);
      postNotice({
        area: "Processes",
        body: entry.command,
        details: entry.command,
        key: `process:${title}:${entry.command}`,
        kind: "success",
        mono: true,
        title,
      });
    },
    onError: (reason: string) => void postFailure(failed, reason, { area: "Processes" }),
  };
}

/** Stop a service or kill a running process, and say how it went. */
export function useCancelProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useCancelEntry(
    project,
    notices((entry) => (entry.service ? "Stopped service" : "Killed"), "Couldn't stop it"),
  );
}

/** Remove an entry only while it is queued, and say how it went. */
export function useRemoveQueuedProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useRemoveQueuedEntry(
    project,
    notices("Removed from queue", "Couldn't remove it from the queue"),
  );
}

/** Run one waiting entry now, past the pool's pricing, and say how it went. */
export function useForceProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useForceEntry(project, notices("Running", "Couldn't run it"));
}

/** Stop counting one entry: free its slot without killing it; say how it went. */
export function useUntrackProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useUntrackEntry(project, notices("Stopped counting", "Couldn't stop counting it"));
}
