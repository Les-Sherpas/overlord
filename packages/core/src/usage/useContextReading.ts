import { sessionStatusQuery } from "@overlord/api/chat/query";
import { useQuery } from "@tanstack/react-query";
import { type ContextTone, contextTone } from "./context";

/** How much of its context window a running session fills, as the footer and the composer say it. */
export type ContextReading = {
  readonly percent: number;
  readonly tone: ContextTone;
  /** Whether the agent itself reports a compaction under way. */
  readonly compacting: boolean;
  /** Whether a turn runs. */
  readonly working: boolean;
};

/**
 * `session`'s context share, from its status; null while the session has no running session or the agent reports no
 * usage: unknown is not 0%.
 */
export function useContextReading(session: string, project: string): ContextReading | null {
  const data = useQuery(sessionStatusQuery(session, project)).data;
  if (data === undefined || data === null || !data.running || data.context === null) {
    return null;
  }
  return {
    compacting: data.compacting,
    percent: Math.round(data.context.percent),
    tone: contextTone(data.context.percent),
    working: data.working === true,
  };
}
