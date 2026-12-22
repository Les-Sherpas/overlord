import { type Query, type QueryClient, useQueryClient } from "@tanstack/react-query";
import type { Todo, TodosPage } from "../client/types.gen";
import { todosKey } from "../todos";

type Patch = { level?: Todo["level"] | undefined; state?: Todo["state"] | undefined };

/**
 * Shows a pick in each cached page that holds the row, without changing its order. Settling the pick keeps its fields
 * on acceptance and rolls back only the fields it still owns on refusal.
 */
export type TodoPatcher = (id: string, patch: Patch) => (accepted: boolean) => void;

export function todoPatcher(queryClient: QueryClient, project: string): TodoPatcher {
  const key = todosKey(project);
  return (id, patch) => {
    const key = todosKey(project);
    // A poll landing after the patch would draw the todo as it was until the action's own refetch.
    void queryClient.cancelQueries({ queryKey: key });
    const saved = queryClient.getQueriesData({ queryKey: key });
    queryClient.setQueriesData({ queryKey: key }, (data: unknown) => patchItems(data, id, patch));
    return () => {
      for (const [k, data] of saved) {
        queryClient.setQueryData(k, data);
      }
    };
  };
}

/** `todoPatcher` over the app's query client. */
export function useTodoPatcher(project: string): TodoPatcher {
  return todoPatcher(useQueryClient(), project);
}
