import { queryOptions } from "@tanstack/react-query";
import { getApiActionsDueQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiActionsDue } from "../client/sdk.gen";
import { sdkQuery } from "../query";

const readActionsDue = sdkQuery(getApiActionsDue, getApiActionsDueQueryKey);

/**
 * The pull requests waiting on the user and the legacy list's lines, as overlordd last read them; a read asks for a fresh
 * one when it is stale. The change stream's `actions-due` topic re-reads it once that read finished.
 */
export function actionsDueQuery(project: string) {
  return queryOptions(readActionsDue({ query: { project } }));
}
