import type { QueryClient } from "@tanstack/react-query";
import { snapshotQuery } from "../snapshot";
import { inboxQuery, type TodosView, todosOn } from "../todos";

/** What the Inbox reads: the workspace, the table's view, and the page with its size. */
export type InboxReads = {
  readonly project: string;
  readonly view: TodosView;
  readonly page: number;
  readonly size: number;
};

/** Warm the Inbox's reads: the snapshot, then, while Vigie is on, the page of todos. */
export async function prefetchInbox(queryClient: QueryClient, reads: InboxReads): Promise<void> {
  await queryClient.prefetchQuery(snapshotQuery(reads.project));
  // Vigie off: no todo is read, not even to warm the page.
  const snapshot = queryClient.getQueryData(snapshotQuery(reads.project).queryKey);
  if (snapshot !== undefined && todosOn(snapshot)) {
    await queryClient.prefetchQuery(inboxQuery(reads.project, reads.view, reads.page, reads.size));
  }
}
