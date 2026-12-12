// @vitest-environment jsdom
import { invalidateTopics } from "@overlord/api/shell/changes";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { TitleRef } from "./entries";
import { useTitles } from "./useTitles";

/** overlordd's `maxItems` on `TitlesBody` (`api/schema.rs`): the most items one titles request may carry. */
const ITEMS_MAX = 4000;

/** overlordd's `POST /sessions/{id}/titles`: refuses more than its `maxItems` items, else titles every one asked. */
function titlesRoute(asked: TitleRef[][]) {
  return {
    "POST /api/sessions/:id/titles": ({ body }: { body: unknown }) => {
      if (
        !(typeof body === "object" && body !== null && "items" in body && Array.isArray(body.items))
      ) {
        throw new Error("a titles request carries its items");
      }
      const items: TitleRef[] = body.items;
      asked.push(items);
      if (items.length > ITEMS_MAX) {
        return Response.json({ error: "✖ at most 4000 items\n  → at items" }, { status: 400 });
      }
      return {
        enabled: true,
        pending: 0,
        titles: items.map((i) => ({ ...i, title: `title of ${i.key}` })),
      };
    },
  } as const;
}

function refsUpTo(count: number): TitleRef[] {
  return Array.from({ length: count }, (_, i) => ({ key: `user:${i}`, role: "user" as const }));
}

function wrapper({ children }: { readonly children: ReactNode }) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return createElement(QueryClientProvider, { client }, children);
}

describe("the titles of a long session", () => {
  it("asks for at most what overlordd takes, the newest first, then only the ones still untitled", async () => {
    const asked: TitleRef[][] = [];
    serve(titlesRoute(asked));
    const { result, rerender } = renderHook(({ refs }) => useTitles("Lead", "/p", refs, true), {
      initialProps: { refs: refsUpTo(4500) },
      wrapper,
    });
    await waitFor(() => expect(result.current.size).toBe(ITEMS_MAX));
    expect(asked[0]?.length).toBe(ITEMS_MAX);
    expect(result.current.get("user|user:4499")).toBe("title of user:4499");
    expect(result.current.has("user|user:499")).toBe(false);

    // A new message asks for itself and the older ones left over, not again for the 4000 already titled.
    rerender({ refs: refsUpTo(4501) });
    await waitFor(() => expect(result.current.size).toBe(4501));
    expect(asked.length).toBe(2);
    expect(asked[1]?.map((r) => r.key)).toEqual([...refsUpTo(500).map((r) => r.key), "user:4500"]);
  });
});

describe("the titles still being written", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("are asked again when the stream says the session's titles changed, never on a timer", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let pending = 2;
    const asked: TitleRef[][] = [];
    serve({
      "POST /api/sessions/:id/titles": ({ body }) => {
        const items = (body as { items: TitleRef[] }).items;
        asked.push(items);
        return pending > 0
          ? { enabled: true, pending, titles: [] }
          : {
              enabled: true,
              pending: 0,
              titles: items.map((i) => ({ ...i, title: `title of ${i.key}` })),
            };
      },
    });
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const refs = refsUpTo(2);
    const { result } = renderHook(() => useTitles("Lead", "/p", refs, true), {
      wrapper: ({ children }: { readonly children: ReactNode }) =>
        createElement(QueryClientProvider, { client }, children),
    });
    await waitFor(() => expect(asked).toHaveLength(1));
    await act(() => vi.advanceTimersByTimeAsync(20_000));
    expect(asked).toHaveLength(1);
    pending = 0;
    await act(() => invalidateTopics(client, "/p", ["titles:Lead"]));
    await waitFor(() => expect(result.current.get("user|user:1")).toBe("title of user:1"));
    expect(asked).toHaveLength(2);
  });
});
