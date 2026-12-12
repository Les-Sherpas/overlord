import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import type { Todo } from "../client/types.gen";
import { todosKey } from "../todos";

/**
 * Writes a patch into the todo `id` wherever a todos read holds it (every page under `todosKey`), at once, so a pick
 * shows before overlordd answers; the call it returns puts those reads back as they were (a refusal). The order stays
 * the read's: the refetch the action ends with re-sorts the rows, once the menu that made the change has closed.
 */
export type TodoPatcher = (id: string, patch: Partial<Pick<Todo, "level" | "state">>) => () => void;

export function todoPatcher(queryClient: QueryClient, project: string): TodoPatcher {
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

/** A todos page (`{items, …}`) with the todo `id` patched; any other read as it is. */
function patchItems(data: unknown, id: string, patch: object): unknown {
  if (typeof data !== "object" || data === null || !("items" in data)) {
    return data;
  }
  const { items } = data;
  if (!Array.isArray(items)) {
    return data;
  }
  return {
    ...data,
    items: items.map((t: unknown) =>
      typeof t === "object" && t !== null && "id" in t && t.id === id ? { ...t, ...patch } : t,
    ),
  };
}
