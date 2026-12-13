// @vitest-environment jsdom
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MemoryFilter } from "./routeSearch";
import { useMemoryPage } from "./useMemoryPage";

const PAGE = {
  backend: "local",
  docs: 0,
  query: "",
  reason: null,
  rerank: null,
  rows: [],
  total: 0,
  vector: null,
};

let calls: Call[];
beforeEach(() => {
  calls = serve({ "GET /api/memory": () => PAGE });
});

function wrapper({ children }: { readonly children: ReactNode }) {
  return createElement(
    QueryClientProvider,
    { client: new QueryClient({ defaultOptions: { queries: { retry: false } } }) },
    children,
  );
}

const NONE: MemoryFilter = { range: "any", searched: "", sources: [] };

describe("useMemoryPage's filter", () => {
  it("reads what the route gives and reports every change instead of keeping it", async () => {
    const onFilter = vi.fn();
    const { result, rerender } = renderHook(
      ({ filter }) => useMemoryPage("/p", () => 1_800_000_000_000, filter, onFilter),
      { initialProps: { filter: NONE }, wrapper },
    );
    act(() => result.current.setSources(["retain", "pin"]));
    expect(onFilter).toHaveBeenLastCalledWith({ ...NONE, sources: ["pin", "retain"] });
    expect(result.current.sources).toEqual([]);
    act(() => result.current.setRange("week"));
    expect(onFilter).toHaveBeenLastCalledWith({ ...NONE, range: "week" });
    act(() => result.current.setDraft("guard "));
    act(() => result.current.submit());
    expect(onFilter).toHaveBeenLastCalledWith({ ...NONE, searched: "guard" });
    rerender({ filter: { range: "week", searched: "guard", sources: ["pin"] } });
    expect(result.current.filtered).toBe(true);
    await waitFor(() => expect(calls.at(-1)?.query.q).toBe("guard"));
    expect(calls.at(-1)?.query.source).toBe("pin");
    expect(Number(calls.at(-1)?.query.since)).toBe(1_800_000_000 - 7 * 86_400);
  });

  it("puts a search it did not type (Back, a link) in the box, and Clear empties both", () => {
    const onFilter = vi.fn();
    const { result, rerender } = renderHook(
      ({ filter }) => useMemoryPage("/p", Date.now, filter, onFilter),
      { initialProps: { filter: { ...NONE, searched: "first" } }, wrapper },
    );
    expect(result.current.draft).toBe("first");
    rerender({ filter: { ...NONE, searched: "second" } });
    expect(result.current.draft).toBe("second");
    act(() => result.current.clear());
    expect(result.current.draft).toBe("");
    expect(onFilter).toHaveBeenLastCalledWith({ ...NONE, searched: "" });
  });
});
