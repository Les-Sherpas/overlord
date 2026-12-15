import type { ProcessEntry } from "@overlord/api/client/types.gen";
import { useCancelEntry, useForceEntry, useUntrackEntry } from "@overlord/api/processes/query";
import { postFailure, postNotice } from "@/features/notify/notify";

/**
 * What the queue says of a verb: a receipt on success, naming the verb over the entry's command (the whole command is
 * kept under Details in the centre), and a failure under `failed` with the reason. `verb` (or its answer for the entry) is said on the entry's
 * command, `failed` is the failure's title.
 */
function notices(verb: string | ((entry: ProcessEntry) => string), failed: string) {
  const said = (entry: ProcessEntry) => (typeof verb === "string" ? verb : verb(entry));
  return {
    onDone: (entry: ProcessEntry) =>
      void postNotice({
        area: "Processes",
        body: entry.command,
        details: entry.command,
        key: `process:${said(entry)}:${entry.command}`,
        kind: "success",
        mono: true,
        title: said(entry),
      }),
    onError: (reason: string) => void postFailure(failed, reason, { area: "Processes" }),
  };
}

/** End one entry, and say how it went: a queued one is removed from the queue (it never started), a running one is killed. */
export function useCancelProcess(project: string): (entry: ProcessEntry) => Promise<void> {
  return useCancelEntry(
    project,
    notices(
      (entry) =>
        !entry.running && !entry.service
          ? "Removed from queue"
          : entry.service
            ? "Stopped service"
            : "Killed",
      "Couldn't stop it",
    ),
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
