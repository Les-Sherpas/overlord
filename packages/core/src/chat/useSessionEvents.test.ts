// @vitest-environment jsdom
import { setPlatform } from "@overlord/api/platform";
import { fakeEventStreams } from "@overlord/api/testing/fakeEventStream";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { testPlatform } from "@overlord/api/testing/platform";
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useSessionEvents } from "./useSessionEvents";

/** A transcript read of a session file the page holds whole. */
const PAGE = {
  above: 0,
  before: null,
  entries: [],
  lines: 0,
  next: "0",
  reset: null,
  session: "/sessions/ann.jsonl",
};

/** The user's message `n`, as the transcript draws it. */
const said = (n: number) => ({
  at: n,
  id: `e${n}`,
  key: `user:${n}`,
  role: "user",
  text: `message ${n}`,
  ts: null,
});

const texts = (entries: readonly { readonly text: string }[]) => entries.map((e) => e.text);

let streams = fakeEventStreams();

beforeEach(() => {
  streams = fakeEventStreams();
  setPlatform(testPlatform({ openEventStream: streams.openEventStream }));
  serve({
    "GET /api/sessions/:id/transcript": () => ({
      entries: [],
      above: 0,
      before: null,
      lines: 0,
      next: "0",
      reset: null,
      session: "/sessions/ann.jsonl",
    }),
  });
});

afterEach(() => {
  vi.useRealTimers();
});

describe("useSessionEvents", () => {
  it("joins once at the transcript's cursor, reports the open stream, and closes it on unmount", async () => {
    const { result, unmount } = renderHook(() => useSessionEvents("Ann", "workspace"));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    const source = streams.all[0];
    expect(source?.url).toContain("after=0");
    act(() => source?.open());
    await waitFor(() => expect(result.current.connected).toBe(true));
    // One `entry` frame reaches the fold: the conversation grows without another read.
    const entry = {
      at: null,
      id: null,
      key: "assistant:1",
      role: "assistant",
      text: "hi",
      ts: null,
    };
    act(() => source?.emit("entry", JSON.stringify(entry), "7"));
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
    expect(result.current.state.entries[0]?.text).toBe("hi");
    unmount();
    expect(source?.closed).toBe(true);
  });

  it("reads the transcript again and joins anew after a reset", async () => {
    renderHook(() => useSessionEvents("Ann", "workspace"));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    const first = streams.all[0];
    act(() =>
      first?.emit("overlord", JSON.stringify({ reason: "overlordd restarted", type: "reset" })),
    );
    // RESET_REJOIN_MS: the hook waits, then reads and joins once more.
    await waitFor(() => expect(streams.all.length).toBe(2), { timeout: 3_000 });
    expect(first?.closed).toBe(true);
    expect(streams.all[1]?.url).toContain("after=0");
  });

  it("ends a send whose echo the next read holds, when a reset dropped the frame that carried it", async () => {
    let held: unknown[] = [];
    serve({
      "GET /api/sessions/:id/transcript": () => ({
        entries: held,
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/ann.jsonl",
      }),
    });
    const { result } = renderHook(() => useSessionEvents("Ann", "workspace"));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => {
      result.current.begin({ message: "hello" });
    });
    expect(result.current.sent).toHaveLength(1);
    held = [{ at: 5, id: "e1", key: "user:5", role: "user", text: "hello", ts: null }];
    act(() =>
      streams.all[0]?.emit("overlord", JSON.stringify({ reason: "lagged", type: "reset" })),
    );
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1), { timeout: 3_000 });
    expect(result.current.sent).toEqual([]);
  });

  it("reload reads the conversation again from where the agent is now and drops what the old read held", async () => {
    const entry = (n: number) => ({
      at: null,
      id: `e${n}`,
      key: `user:${n}`,
      role: "user",
      text: `message ${n}`,
      ts: null,
    });
    let held = [entry(1), entry(2), entry(3)];
    serve({
      "GET /api/sessions/:id/transcript": () => ({
        entries: held,
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/ann.jsonl",
      }),
    });
    const { result } = renderHook(() => useSessionEvents("Ann", "workspace"));
    await waitFor(() => expect(result.current.state.entries).toHaveLength(3));
    held = [entry(1)];
    act(() => result.current.reload());
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
    expect(streams.all).toHaveLength(2);
    expect(streams.all[0]?.closed).toBe(true);
    expect(result.current.loaded).toBe(true);
  });

  it("waits longer before each join that a reset ends at once, so a stream that keeps resetting is not reread in a loop", async () => {
    renderHook(() => useSessionEvents("Ann", "workspace"));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    const frame = JSON.stringify({ reason: "closed", type: "reset" });
    act(() => streams.all[0]?.emit("overlord", frame));
    await act(() => vi.advanceTimersByTimeAsync(500));
    await vi.waitFor(() => expect(streams.all).toHaveLength(2));
    // Reset again straight after joining: the next join waits twice as long.
    act(() => streams.all[1]?.emit("overlord", frame));
    await act(() => vi.advanceTimersByTimeAsync(600));
    expect(streams.all).toHaveLength(2);
    await act(() => vi.advanceTimersByTimeAsync(400));
    await vi.waitFor(() => expect(streams.all).toHaveLength(3));
  });

  it("drops a frame that does not fit without calling the conversation unread", async () => {
    const quiet = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { result } = renderHook(() => useSessionEvents("Ann", "workspace"));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.all[0]?.emit("overlord", JSON.stringify({ type: "hello" })));
    expect(result.current.error).toBeNull();
    expect(quiet).toHaveBeenCalledOnce();
    quiet.mockRestore();
  });

  it("waits for a stopped session to run again instead of rejoining every few seconds", async () => {
    const { rerender } = renderHook(
      ({ running }) => useSessionEvents("Ann", "workspace", running),
      {
        initialProps: { running: false },
      },
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    const first = streams.all[0];
    // Fake from the failure on, so a retry it scheduled would fire below.
    vi.useFakeTimers();
    act(() => first?.fail(true));
    expect(first?.closed).toBe(true);
    // FAILED_REJOIN_MS passes with no new read.
    await act(() => vi.advanceTimersByTimeAsync(3_200));
    expect(streams.all).toHaveLength(1);
    vi.useRealTimers();
    rerender({ running: true });
    await waitFor(() => expect(streams.all).toHaveLength(2));
  });

  describe("a session with no conversation recorded yet", () => {
    const unrecorded = (): Response => Response.json({ error: "no transcript" }, { status: 404 });
    const transcript = {
      entries: [],
      above: 0,
      before: null,
      lines: 0,
      next: "0",
      reset: null,
      session: "/sessions/ann.jsonl",
    };

    it("is an empty conversation, not an error, read again until it has one", async () => {
      let recorded = false;
      const calls = serve({
        "GET /api/sessions/:id/transcript": () => (recorded ? transcript : unrecorded()),
      });
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
      const { result } = renderHook(() => useSessionEvents("Ann", "workspace", true));
      await act(() => vi.advanceTimersByTimeAsync(100));
      expect(calls).toHaveLength(1);
      expect(result.current.unrecorded).toBe(true);
      expect(result.current.error).toBeNull();
      expect(streams.all).toHaveLength(0);
      recorded = true;
      await act(() => vi.advanceTimersByTimeAsync(3_000));
      expect(calls).toHaveLength(2);
      expect(result.current.unrecorded).toBe(false);
      expect(streams.all).toHaveLength(1);
    });

    it("waits for a stopped session to run instead of reading every few seconds", async () => {
      const calls = serve({ "GET /api/sessions/:id/transcript": unrecorded });
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
      const { result, rerender } = renderHook(
        ({ running }) => useSessionEvents("Ann", "workspace", running),
        { initialProps: { running: false } },
      );
      await act(() => vi.advanceTimersByTimeAsync(100));
      expect(result.current.unrecorded).toBe(true);
      await act(() => vi.advanceTimersByTimeAsync(3_200));
      expect(calls).toHaveLength(1);
      rerender({ running: true });
      await act(() => vi.advanceTimersByTimeAsync(100));
      expect(calls).toHaveLength(2);
    });
  });

  it("reads again after a failed read while the session runs, and says why it could not", async () => {
    let failing = true;
    const calls = serve({
      "GET /api/sessions/:id/transcript": () =>
        failing
          ? Response.json({ error: "overlordd is down" }, { status: 500 })
          : { ...PAGE, entries: [] },
    });
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    const { result } = renderHook(() => useSessionEvents("Ann", "workspace", true));
    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(result.current.error).toBe("overlordd is down");
    expect(calls).toHaveLength(1);
    failing = false;
    await act(() => vi.advanceTimersByTimeAsync(3_000));
    expect(calls).toHaveLength(2);
    expect(result.current.error).toBeNull();
  });

  it("shows the stream as paused when the transport is reconnecting it, without joining again", async () => {
    const calls = serve({
      "GET /api/sessions/:id/transcript": () => ({
        entries: [],
        above: 0,
        before: null,
        lines: 0,
        next: "0",
        reset: null,
        session: "/sessions/ann.jsonl",
      }),
    });
    const { result } = renderHook(() => useSessionEvents("Ann", "workspace", true));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.last().open());
    await waitFor(() => expect(result.current.connected).toBe(true));
    act(() => streams.last().fail());
    expect(result.current.connected).toBe(false);
    expect(streams.all).toHaveLength(1);
    expect(streams.last().closed).toBe(false);
    expect(calls).toHaveLength(1);
  });

  it("shows nothing of the previous session while the next one is read", async () => {
    const entry = {
      at: null,
      id: null,
      key: "assistant:1",
      role: "assistant",
      text: "hi",
      ts: null,
    };
    serve({
      "GET /api/sessions/:id/transcript": ({ params }) =>
        params["id"] === "Ann"
          ? { ...PAGE, entries: [entry], next: "1" }
          : Response.json({ error: "no transcript" }, { status: 404 }),
    });
    const { result, rerender } = renderHook(
      ({ session }) => useSessionEvents(session, "workspace"),
      {
        initialProps: { session: "Ann" },
      },
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.last().open());
    await waitFor(() => expect(result.current.connected).toBe(true));
    expect(result.current.state.entries).toHaveLength(1);
    rerender({ session: "Bob" });
    expect(result.current.connected).toBe(false);
    await waitFor(() => expect(result.current.unrecorded).toBe(true));
    expect(result.current.state.entries).toHaveLength(0);
    expect(streams.all[0]?.closed).toBe(true);
  });
});
