import { queryOptions } from "@tanstack/react-query";
import {
  getApiRolesByRoleAssemblyQueryKey,
  getApiSessionsByIdSystemPromptQueryKey,
} from "../client/@tanstack/react-query.gen";
import { getApiRolesByRoleAssembly, getApiSessionsByIdSystemPrompt } from "../client/sdk.gen";
import type { Profile } from "../client/types.gen";
import { sdkQuery } from "../query";

const readSystemPrompt = sdkQuery(
  getApiSessionsByIdSystemPrompt,
  getApiSessionsByIdSystemPromptQueryKey,
);
const readRoleAssembly = sdkQuery(getApiRolesByRoleAssembly, getApiRolesByRoleAssemblyQueryKey);

/**
 * The exact system prompt `session`'s agent holds, every character under a labelled span. Read when the view mounts
 * and on Read again; a refusal (the session is not running) is an answer, so it is not retried.
 */
export function sessionSystemPromptQuery(project: string, session: string) {
  return queryOptions({
    ...readSystemPrompt({ path: { id: session }, query: { project } }),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
  });
}

/** What a session of `role` reads of Overlord's prompt, rendered for a stand-in session, in labelled pieces. */
export function roleAssemblyQuery(project: string, role: Profile) {
  return queryOptions({
    ...readRoleAssembly({ path: { role }, query: { project } }),
    retry: false,
  });
}
