import type { QueryClient } from "@tanstack/react-query";
import { sessionStatusQuery } from "../chat/query";
import { sessionsQuery } from "../shell/query";

/**
 * Warm the home: the sessions, then the main session's status, so the chat does not wait for one read after the
 * other. The Brief's snapshot is the shell's poll, which runs only for a workspace overlordd records.
 */
export async function prefetchHome(queryClient: QueryClient, project: string): Promise<void> {
  const sessions = sessionsQuery(project);
  await queryClient.prefetchQuery(sessions);
  const main = queryClient.getQueryData(sessions.queryKey)?.find((s) => s.main);
  if (main !== undefined) {
    await queryClient.prefetchQuery(sessionStatusQuery(main.session, project));
  }
}
