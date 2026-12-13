/**
 * The reads the change stream keeps fresh: a route's loader warms one and the page mounting after it takes that read as
 * is, so a navigation asks overlordd once; an invalidation (a write's, or a `changed` topic's) still reads again at once.
 */

import { sessionStatusQuery } from "@overlord/api/chat/query";
import { zTodos } from "@overlord/api/client/zod.gen";
import { processesQuery } from "@overlord/api/processes/query";
import { sessionsQuery } from "@overlord/api/shell/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { type Handler, notFound, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { todosPage } from "@overlord/api/testing/todos";
import { todosSummaryQuery } from "@overlord/api/todos";
import { QueryClient, QueryClientProvider, type QueryKey, useQuery } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { describe, expect, it } from "vitest";

const P = "/p";

const AXIS = {
  sessions: 0,
  builds: 0,
  left: 9000,
  measured: null,
  other: 0,
  reserve: 1000,
  total: 10_000,
};

/**
 * A read as this test drives it: the loader's prefetch (`warm`), the page's hook (`mount`) and the key a write
 * invalidates. Each factory is called in place, so its own options type reaches `prefetchQuery` and `useQuery`.
 */
interface Read {
  readonly answer: Handler;
  readonly path: string;
  readonly warm: (client: QueryClient) => Promise<void>;
  readonly mount: () => { readonly isSuccess: boolean };
  readonly key: () => QueryKey;
}

const READS: readonly Read[] = [
  {
    answer: () => fixture,
    key: () => snapshotQuery(P).queryKey,
    mount: () => useQuery(snapshotQuery(P)),
    path: "/api/snapshot",
    warm: (client) => client.prefetchQuery(snapshotQuery(P)),
  },
  {
    answer: () => todosPage(zTodos.parse(fixture.todos), { limit: "0" }),
    key: () => todosSummaryQuery(P).queryKey,
    mount: () => useQuery(todosSummaryQuery(P)),
    path: "/api/todos",
    warm: (client) => client.prefetchQuery(todosSummaryQuery(P)),
  },
  {
    answer: () => [],
    key: () => sessionsQuery(P).queryKey,
    mount: () => useQuery(sessionsQuery(P)),
    path: "/api/sessions",
    warm: (client) => client.prefetchQuery(sessionsQuery(P)),
  },
  {
    answer: () => ({
      sessions: 0,
      cpu: AXIS,
      enabled: true,
      entries: [],
      held: null,
      ram: AXIS,
      source: "declared" as const,
    }),
    key: () => processesQuery(P).queryKey,
    mount: () => useQuery(processesQuery(P)),
    path: "/api/processes",
    warm: (client) => client.prefetchQuery(processesQuery(P)),
  },
  // No child for Ann: a 404 reads as "not running", a value like any other.
  {
    answer: notFound,
    key: () => sessionStatusQuery("Ann", P).queryKey,
    mount: () => useQuery(sessionStatusQuery("Ann", P)),
    path: "/api/sessions/Ann/status",
    warm: (client) => client.prefetchQuery(sessionStatusQuery("Ann", P)),
  },
];

describe("a streamed read warmed by a loader", () => {
  it.each(READS)("$path is read once by the loader and the page after it", async (read) => {
    const calls = serve({ [`GET ${read.path}`]: read.answer });
    const queryClient = new QueryClient();
    await read.warm(queryClient);
    const wrapper = ({ children }: { readonly children: ReactNode }) => (
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    );
    const { result } = renderHook(() => read.mount(), { wrapper });
    await waitFor(() => expect(result.current.isSuccess).toBe(true));
    expect(calls.filter((c) => c.path === read.path)).toHaveLength(1);

    await queryClient.invalidateQueries({ queryKey: read.key() });
    expect(calls.filter((c) => c.path === read.path)).toHaveLength(2);
  });
});
