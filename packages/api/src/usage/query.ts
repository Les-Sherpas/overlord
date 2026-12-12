import { queryOptions } from "@tanstack/react-query";
import { getApiUsageStatusQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiUsageStatus } from "../client/sdk.gen";
import { sdkQuery } from "../query";

/** How often overlordd reads Mimic's line while a page is open (the change stream's `usage` topic): the bar's clock step. */
export const USAGE_EVERY_MS = 15_000;

const readUsageStatus = sdkQuery(getApiUsageStatus, getApiUsageStatusQueryKey);

/** The usage bar's one query: Mimic's status, or none when Mimic does not answer; the stream's `usage` topic re-reads it. */
export function usageStatusQuery(project: string) {
  return queryOptions(readUsageStatus({ query: { project } }));
}
