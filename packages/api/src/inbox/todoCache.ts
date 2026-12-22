import { type Query, type QueryClient, useQueryClient } from "@tanstack/react-query";
import type { Todo, TodosPage } from "../client/types.gen";
import { todosKey } from "../todos";

type Patch = { level?: Todo["level"] | undefined; state?: Todo["state"] | undefined };

/**
 * Shows a pick in each cached page that holds the row, without changing its order. Settling the pick keeps its fields
 * on acceptance and rolls back only the fields it still owns on refusal.
 */
export type TodoPatcher = (id: string, patch: Patch) => (accepted: boolean) => void;

type FieldEdits<T> = { base: T; readonly pending: { readonly value: T }[] };
type RowEdits = { level?: FieldEdits<Todo["level"]>; state?: FieldEdits<Todo["state"]> };
type PageEdits = { readonly rows: Map<string, RowEdits>; readonly release: () => void };

const journals = new WeakMap<Query, PageEdits>();

type SettleField<T> = (accepted: boolean, current?: T) => T | undefined;

function stage<T>(edits: FieldEdits<T>, value: T): SettleField<T> {
  // Identity, not value, owns a generation: two picks of the same value still settle independently.
  const generation = { value };
  edits.pending.push(generation);
  return (accepted, current) => {
    const index = edits.pending.indexOf(generation);
    if (index < 0) return undefined;
    if (accepted) {
      edits.base = value;
      // Earlier writes may still finish, but may no longer replace this accepted value.
      edits.pending.splice(0, index + 1);
      return undefined;
    }
    const visible = index === edits.pending.length - 1 && current === value;
    edits.pending.splice(index, 1);
    return visible ? (edits.pending.at(-1)?.value ?? edits.base) : undefined;
  };
}

function rebase<T>(edits: FieldEdits<T> | undefined, fresh: T): T {
  if (edits === undefined) return fresh;
  edits.base = fresh;
  return edits.pending.at(-1)?.value ?? fresh;
}

function stageRow(row: RowEdits, todo: Todo, patch: Patch) {
  let level: SettleField<Todo["level"]> | undefined;
  let state: SettleField<Todo["state"]> | undefined;
  if (patch.level !== undefined) {
    row.level ??= { base: todo.level, pending: [] };
    level = stage(row.level, patch.level);
  }
  if (patch.state !== undefined) {
    row.state ??= { base: todo.state, pending: [] };
    state = stage(row.state, patch.state);
  }
  return (accepted: boolean, current?: Todo): Patch => ({
    level: level?.(accepted, current?.level),
    state: state?.(accepted, current?.state),
  });
}

function updatePage(
  client: QueryClient,
  query: Query,
  update: (todo: TodosPage["items"][number]) => Pick<Todo, "level" | "state">,
): void {
  const page = client.getQueryData<TodosPage>(query.queryKey);
  if (page === undefined) return;
  let items: TodosPage["items"] | undefined;
  page.items.forEach((todo, index) => {
    const { level, state } = update(todo);
    if (level !== todo.level || state !== todo.state) {
      items ??= page.items.slice();
      items[index] = { ...todo, level, state };
    }
  });
  if (items !== undefined) {
    client.setQueryData(
      query.queryKey,
      { ...page, items },
      { updatedAt: query.state.dataUpdatedAt },
    );
  }
}

function journal(client: QueryClient, query: Query): PageEdits {
  const existing = journals.get(query);
  if (existing !== undefined) return existing;
  const rows = new Map<string, RowEdits>();
  const stop = client.getQueryCache().subscribe((event) => {
    if (event.query !== query) return;
    if (event.type === "removed") {
      rows.clear();
      release();
    } else if (
      event.type === "updated" &&
      event.action.type === "success" &&
      !event.action.manual
    ) {
      // A stream/panel refetch can land while another write is pending. Keep the fresh fields and order, rebasing
      // just the still-pending picks so a refusal takes them back to the latest read, not the original page.
      updatePage(client, query, (todo) => {
        const row = rows.get(todo.id);
        return row === undefined
          ? todo
          : { level: rebase(row.level, todo.level), state: rebase(row.state, todo.state) };
      });
    }
  });
  const release = () => {
    journals.delete(query);
    stop();
  };
  const entry = { release, rows };
  journals.set(query, entry);
  return entry;
}

function updateRow(client: QueryClient, query: Query, id: string, patch: Patch): void {
  if (patch.level === undefined && patch.state === undefined) return;
  updatePage(client, query, (item) =>
    item.id === id ? { level: patch.level ?? item.level, state: patch.state ?? item.state } : item,
  );
}

type Settle = (accepted: boolean) => void;

function stagePage(client: QueryClient, query: Query, todo: Todo, patch: Patch): Settle {
  const { id } = todo;
  const { release, rows } = journal(client, query);
  const row = rows.get(id) ?? {};
  rows.set(id, row);
  const finish = stageRow(row, todo, patch);
  updateRow(client, query, id, patch);
  return (accepted) => {
    if (rows.get(id) !== row) return;
    // A read may drop this row while the request is pending. Settle the generations even when it is absent.
    const current = accepted
      ? undefined
      : client.getQueryData<TodosPage>(query.queryKey)?.items.find((item) => item.id === id);
    const rollback = finish(accepted, current);
    if (row.level?.pending.length === 0) delete row.level;
    if (row.state?.pending.length === 0) delete row.state;
    if (row.level === undefined && row.state === undefined) rows.delete(id);
    if (rows.size === 0) release();
    updateRow(client, query, id, rollback);
  };
}

export function todoPatcher(queryClient: QueryClient, project: string): TodoPatcher {
  const key = todosKey(project);
  return (id, patch) => {
    const settle: Settle[] = [];
    for (const query of queryClient.getQueryCache().findAll({ queryKey: key })) {
      const page = queryClient.getQueryData<TodosPage>(query.queryKey);
      const todo = page?.items.find((item) => item.id === id);
      if (todo !== undefined) settle.push(stagePage(queryClient, query, todo, patch));
    }
    return (accepted) => {
      for (const finish of settle) finish(accepted);
    };
  };
}

/** `todoPatcher` over the app's query client. */
export function useTodoPatcher(project: string): TodoPatcher {
  return todoPatcher(useQueryClient(), project);
}
