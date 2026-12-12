import { artifactsQuery } from "@overlord/api/artifacts/api";
import type { TicketState } from "@overlord/api/client/types.gen";
import { useQuery } from "@tanstack/react-query";
import { NO_REASON } from "./tag";

/** What follows the state line's colon: what a waiting state waits on, else a blocked one's missing reason. The watcher's summary is the "Now" line's, so it is never repeated here. */
export function stateReason(state: TicketState): string {
  const waitingOn = state.waiting_on?.trim() ?? "";
  if (waitingOn !== "") {
    return waitingOn;
  }
  return state.current_status === "blocked" ? NO_REASON : "";
}

/** The ticket `slug`'s artifacts, newest first; undefined until read, and never read while `enabled` is false. */
export function useTicketArtifacts(project: string, slug: string, enabled: boolean) {
  return useQuery({ ...artifactsQuery(project, { slug }), enabled }).data;
}
