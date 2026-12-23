import { snapshotQuery } from "@overlord/api/snapshot";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import atlasFixture from "@overlord/api/testing/fixtures/task-atlas.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { PropsWithChildren } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useAtlasRead } from "./useAtlasRead";

const sample = atlasFixture.shared;
const project = sample.workspace;
const ownerSnapshot = snapshotOf({ ...snapshotFixture, interval: 1_001 });

function panel() {
  const client = new QueryClient();
  const ownerKey = snapshotQuery(project).queryKey;
  client.setQueryData(ownerKey, ownerSnapshot);
  const wrapper = ({ children }: PropsWithChildren) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return {
    client,
    ownerKey,
    mount: () => renderHook(() => useAtlasRead(project, "atlas-owner"), { wrapper }),
  };
}

function interrupted(status: number, interrupt?: () => unknown) {
  return new Response(
    new ReadableStream({
      pull(controller) {
        controller.error(interrupt?.() ?? new TypeError("connection lost while reading the body"));
      },
    }),
    { status, headers: { "content-type": "application/json" } },
  );
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe("Atlas reads", () => {
  it.each([400, 401, 403, 404])(
    "evicts the graph on HTTP %i even if its body misses the deadline",
    async (status) => {
      const deadline = new AbortController();
      const reply = vi
        .fn()
        .mockReturnValueOnce(sample)
        .mockImplementation(() =>
          interrupted(status, () => deadline.abort(new DOMException("deadline", "TimeoutError"))),
        );
      serve({ "GET /api/tasks/atlas": reply });
      const { result } = panel().mount();
      await waitFor(() => expect(result.current.result?.kind).toBe("snapshot"));

      vi.spyOn(AbortSignal, "timeout").mockReturnValue(deadline.signal);
      await act(async () => {
        await result.current.retry();
      });
      await waitFor(() => expect(result.current.result?.kind).toBe("unavailable"));
      expect(result.current.stale).toBe(false);
      expect(result.current.ownerSnapshot).toBeUndefined();
    },
  );

  it("keeps the last graph for transient failures, then evicts it on malformed payload", async () => {
    const reply = vi
      .fn()
      .mockReturnValueOnce(sample)
      .mockReturnValueOnce(Response.json({ error: "busy" }, { status: 503 }))
      .mockImplementationOnce(() => {
        throw new TypeError("connection refused");
      })
      .mockImplementationOnce(() => interrupted(200))
      .mockImplementationOnce(() =>
        interrupted(200, () => new DOMException("deadline", "TimeoutError")),
      )
      .mockReturnValueOnce({ kind: "snapshot", workspace: project })
      .mockReturnValue(Response.json({ error: "busy" }, { status: 503 }));
    serve({ "GET /api/tasks/atlas": reply });
    const { result } = panel().mount();
    await waitFor(() => expect(result.current.ownerSnapshot).toBe(ownerSnapshot));
    const good = result.current.result;

    for (let attempt = 0; attempt < 4; attempt++) {
      await act(async () => {
        await result.current.retry();
      });
      await waitFor(() => expect(result.current.stale).toBe(true));
      expect(result.current.result).toBe(good);
      expect(result.current.ownerSnapshot).toBeUndefined();
    }
    await act(async () => {
      await result.current.retry();
    });
    await waitFor(() => expect(result.current.result?.kind).toBe("unavailable"));
    expect(result.current.stale).toBe(false);
    await act(async () => {
      await result.current.retry();
    });
    expect(result.current.result?.kind).toBe("unavailable");
    expect(result.current.stale).toBe(false);
  });

  it("ages the exact-scope sample at twice its rounded interval without requesting another", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
    const clock = vi.spyOn(performance, "now").mockReturnValue(0);
    const calls = serve({ "GET /api/tasks/atlas": () => sample });
    const { client, mount } = panel();
    client.setQueryData(snapshotQuery("/another-workspace").queryKey, snapshotOf(snapshotFixture));
    const { result } = mount();
    await waitFor(() => expect(result.current.ownerSnapshot).toBe(ownerSnapshot));

    clock.mockReturnValue(3_999);
    await act(() => vi.advanceTimersByTimeAsync(4_000));
    expect(result.current.stale).toBe(false);
    clock.mockReturnValue(4_000);
    await act(() => vi.advanceTimersByTimeAsync(1));
    expect(result.current.stale).toBe(true);
    expect(result.current.result?.kind).toBe("snapshot");
    expect(result.current.ownerSnapshot).toBeUndefined();
    expect(calls).toHaveLength(1);
  });

  it("cancels the hidden read, skips hidden receipts, and reads only once on return", async () => {
    const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
    let inFlight: AbortSignal | undefined;
    const calls = serve({
      "GET /api/tasks/atlas": ({ request }) => {
        if (calls.length !== 2) return sample;
        inFlight = request.signal;
        return new Promise<never>((_, reject) => {
          request.signal.addEventListener("abort", () => reject(request.signal.reason), {
            once: true,
          });
        });
      },
    });
    const { client, mount, ownerKey } = panel();
    const { result } = mount();
    await waitFor(() => expect(result.current.ownerSnapshot).toBe(ownerSnapshot));
    act(() => {
      client.setQueryData(ownerKey, { ...ownerSnapshot, interval: 1_002 });
    });
    await waitFor(() => expect(inFlight).toBeDefined());
    expect(result.current.ownerSnapshot).toBeUndefined();

    await act(async () => {
      visibility.mockReturnValue("hidden");
      document.dispatchEvent(new Event("visibilitychange"));
      client.setQueryData(ownerKey, { ...ownerSnapshot, interval: 1_003 });
    });
    expect(inFlight?.aborted).toBe(true);
    expect(result.current.stale).toBe(false);
    expect(calls).toHaveLength(2);

    act(() => {
      visibility.mockReturnValue("visible");
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await waitFor(() => expect(result.current.ownerSnapshot?.interval).toBe(1_003));
    expect(calls).toHaveLength(3);
  });

  it("does not reuse a graph when the flag remounts the same scope before GC runs", async () => {
    const reply = vi
      .fn()
      .mockReturnValueOnce(sample)
      .mockImplementation(() => Response.json({ error: "busy" }, { status: 503 }));
    serve({ "GET /api/tasks/atlas": reply });
    const { mount } = panel();
    const old = mount();
    await waitFor(() => expect(old.result.current.result?.kind).toBe("snapshot"));
    old.unmount();
    const fresh = mount();
    expect(fresh.result.current.result).toBeUndefined();
    await waitFor(() => expect(fresh.result.current.result?.kind).toBe("unavailable"));
    expect(fresh.result.current.stale).toBe(false);
  });
});
