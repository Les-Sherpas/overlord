// @vitest-environment jsdom
import type * as AuthModule from "@overlord/api/auth";
import { AuthRefused, meQuery, SessionGone } from "@overlord/api/auth";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { useSession } from "./hooks";

const me = vi.fn<() => Promise<never>>();

vi.mock("@overlord/api/auth", async (original) => {
  const real = await original<typeof AuthModule>();
  return { ...real, meQuery: { ...real.meQuery, queryFn: () => me() } };
});

/** `useSession` mounted over a cache whose `me` had a session, then failed with `error` (a 401 invalidated it). */
function mountedAfter(error: Error) {
  me.mockReset();
  me.mockImplementation(() => Promise.withResolvers<never>().promise);
  const queryClient = new QueryClient();
  queryClient
    .getQueryCache()
    .build(queryClient, { queryKey: meQuery.queryKey })
    .setState({ data: { csrf: "csrf", subject: "owner" }, error, status: "error" });
  const wrapper = ({ children }: { readonly children: ReactNode }) =>
    createElement(QueryClientProvider, { client: queryClient }, children);
  return renderHook(() => useSession(), { wrapper });
}

describe("useSession", () => {
  it("trusts a no-session answer on hand instead of asking again", () => {
    const { result } = mountedAfter(new SessionGone("no session"));
    expect(result.current.error).toBeInstanceOf(SessionGone);
    // A refetch on mount would already show as fetching once the hook has rendered.
    expect(result.current.fetchStatus).toBe("idle");
    expect(me).not.toHaveBeenCalled();
  });

  it("asks again after any other failure", async () => {
    const { result } = mountedAfter(new AuthRefused(0, "Failed to fetch"));
    expect(result.current.fetchStatus).toBe("fetching");
    await waitFor(() => expect(me).toHaveBeenCalledOnce());
  });
});
