import { queryOptions } from "@tanstack/react-query";
import { getApiAgentCountsQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiAgentCounts } from "../client/sdk.gen";
import { sdkQuery } from "../query";

const readAgentCounts = sdkQuery(getApiAgentCounts, getApiAgentCountsQueryKey);

/**
 * Every workspace's sessions, how many of their omp agents run and how many subagents those run now: the host's counts,
 * as the usage line is the host's. The change stream's `agent-counts` topic re-reads it.
 */
export function agentCountsQuery(project: string) {
  return queryOptions(readAgentCounts({ query: { project } }));
}
