// @vitest-environment jsdom
import { useSessionThinking } from "@overlord/api/chat/writes";
import { setPlatform } from "@overlord/api/platform";
import { fakeEventStreams } from "@overlord/api/testing/fakeEventStream";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import { testPlatform } from "@overlord/api/testing/platform";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  type RenderHookOptions,
  render as renderReact,
  renderHook as renderReactHook,
  waitFor,
} from "@testing-library/react";
import { createElement, type ReactNode, useLayoutEffect, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StringStore } from "../stringStore";
import { type ConversationCache, createConversationCache } from "./conversationCache";
import { createTranscriptDepths, type TranscriptDepths } from "./transcriptDepth";
import { type SessionEvents, useSessionEvents } from "./useSessionEvents";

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

/** A tab's session storage: what a reload keeps. */
function memoryStore(): StringStore {
  const values = new Map<string, string>();
  return {
    read: (key) => values.get(key) ?? null,
    write: (key, value) => {
      if (value === null) {
        values.delete(key);
      } else {
        values.set(key, value);
      }
      return true;
    },
  };
}

/**
 * Page `n` of a session file of `pages` pages of 10 lines each, page 1 at the top: it draws message `n`, and its
 * `before` (whose line says which page) reads page `n - 1`.
 */
const page = (n: number, pages: number) => ({
  ...PAGE,
  above: 10 * (n - 1),
  before: n > 1 ? `${100 * (n - 1)}:${10 * (n - 1)}:e${n - 1}` : null,
  entries: [said(n)],
  lines: 10 * pages,
  next: `${100 * pages}:${10 * pages}:e${pages}`,
});

/** Serves a file of `pages()` pages: the latest page, the page a `before` names, or nothing new after an `after`. */
function servePages(pages: () => number) {
  return serve({
    "GET /api/sessions/:id/transcript": ({ query }) => {
      const before = query["before"];
      if (query["after"] !== undefined) {
        return { ...page(pages(), pages()), above: 10 * pages(), before: null, entries: [] };
      }
      return page(before === undefined ? pages() : Number(before.split(":")[1]) / 10, pages());
    },
  });
}

/** What the last `AnnChat` drew. */
const chat: { current: SessionEvents | null } = { current: null };

/** Ann's chat as a page mounts it: a component whose key a route change replaces. */
function AnnChat() {
  chat.current = useSessionEvents("Ann", "workspace", { conversations, depths });
  return null;
}

function RedirectingAnnChat() {
  const [left, setLeft] = useState(false);
  useLayoutEffect(() => setLeft(true), []);
  return left ? null : createElement(AnnChat);
}

let streams = fakeEventStreams();
let tab = memoryStore();
let depths: TranscriptDepths = createTranscriptDepths(tab);
let conversations: ConversationCache = createConversationCache(4);
let queryClient: QueryClient;

function wrapper({ children }: { readonly children: ReactNode }) {
  return createElement(QueryClientProvider, { client: queryClient }, children);
}

function render(ui: ReactNode) {
  return renderReact(ui, { wrapper });
}

function renderHook<Result, Props>(
  callback: (props: Props) => Result,
  options?: RenderHookOptions<Props>,
) {
  return renderReactHook(callback, { ...options, wrapper });
}

beforeEach(() => {
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  streams = fakeEventStreams();
  tab = memoryStore();
  depths = createTranscriptDepths(tab);
  conversations = createConversationCache(4);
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
    const { result, unmount } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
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

  it("rereads native thinking only for the session whose live model changed", async () => {
    let current = "medium";
    const calls = serve({
      "GET /api/sessions/:id/transcript": () => PAGE,
      "GET /api/sessions/:id/thinking": () => ({ current, levels: ["low", "medium"], model: null }),
    });
    const { result, rerender } = renderHook(
      ({ session }) => {
        useSessionEvents(session, "workspace", { conversations, depths });
        const ann = useSessionThinking("Ann", "workspace", true);
        const bob = useSessionThinking("Bob", "workspace", true);
        const otherProject = useSessionThinking("Ann", "other-workspace", true);
        return [ann.data?.current, bob.data?.current, otherProject.data?.current];
      },
      { initialProps: { session: "Ann" } },
    );
    await waitFor(() => expect(result.current).toEqual(["medium", "medium", "medium"]));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    const annStream = streams.last();
    const changed = JSON.stringify({ type: "model_changed" });
    current = "low";
    act(() => annStream.emit("agent", changed, "1.1"));
    await waitFor(() => expect(result.current).toEqual(["low", "medium", "medium"]));

    rerender({ session: "Bob" });
    await waitFor(() => expect(streams.all).toHaveLength(2));
    expect(annStream.closed).toBe(true);
    current = "off";
    act(() => {
      annStream.emit("agent", changed, "1.2");
      streams.last().emit("agent", changed, "2.1");
    });
    await waitFor(() => expect(result.current).toEqual(["low", "off", "medium"]));
    expect(calls.filter(({ path }) => path.endsWith("/thinking"))).toHaveLength(5);
  });

  it("reads the transcript again and joins anew after a reset", async () => {
    renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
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
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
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
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(result.current.state.entries).toHaveLength(3));
    held = [entry(1)];
    act(() => result.current.reload());
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
    expect(streams.all).toHaveLength(2);
    expect(streams.all[0]?.closed).toBe(true);
    expect(result.current.loaded).toBe(true);
  });

  it("joins again after a reset by reading only what came after the last entry it holds, keeping what it drew", async () => {
    const calls = serve({
      "GET /api/sessions/:id/transcript": ({ query }) =>
        query["after"] === undefined
          ? { ...PAGE, entries: [said(1), said(2)], lines: 2, next: "20:2:e2" }
          : { ...PAGE, entries: [said(4)], lines: 4, next: "40:4:e4" },
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    expect(streams.all[0]?.url).toContain("after=20%3A2%3Ae2");
    // The stream's catch-up read sends one more persisted entry: the next read starts after it.
    act(() => streams.all[0]?.emit("entry", JSON.stringify(said(3)), "30:3:e3"));
    act(() =>
      streams.all[0]?.emit("overlord", JSON.stringify({ reason: "lagged", type: "reset" })),
    );
    // The join opens the next stream before React commits what it read: wait for the drawn entries, not the stream.
    await waitFor(
      () =>
        expect(texts(result.current.state.entries)).toEqual([
          "message 1",
          "message 2",
          "message 3",
          "message 4",
        ]),
      { timeout: 3_000 },
    );
    expect(calls.map((c) => c.query["after"])).toEqual([undefined, "30:3:e3"]);
    expect(streams.all[1]?.url).toContain("after=40%3A4%3Ae4");
    expect(result.current.history.lines).toBe(4);
    expect(result.current.history.dropped).toBeNull();
  });

  it("does not draw twice an entry the read repeats from the stream, and keeps the turn running", async () => {
    serve({
      "GET /api/sessions/:id/transcript": ({ query }) =>
        query["after"] === undefined
          ? { ...PAGE, entries: [said(1)], next: "10:1:e1" }
          : { ...PAGE, entries: [said(2), said(2)], lines: 2, next: "20:2:e2" },
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.all[0]?.emit("entry", JSON.stringify(said(2)), "20:2:e2"));
    act(() => streams.all[0]?.emit("agent", JSON.stringify({ type: "agent_start" })));
    act(() =>
      streams.all[0]?.emit("overlord", JSON.stringify({ reason: "lagged", type: "reset" })),
    );
    // Only the read's line count tells the join was drawn: the stream alone already drew both messages.
    await waitFor(() => expect(result.current.history.lines).toBe(2), { timeout: 3_000 });
    expect(texts(result.current.state.entries)).toEqual(["message 1", "message 2"]);
    expect(result.current.state.busy).toBe(true);
  });

  it("joins again after a stream that closed for good without dropping what it drew", async () => {
    serve({
      "GET /api/sessions/:id/transcript": ({ query }) =>
        query["after"] === undefined
          ? { ...PAGE, entries: [said(1)], next: "10:1:e1" }
          : { ...PAGE, entries: [said(2)], next: "20:2:e2" },
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }, true),
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    act(() => streams.all[0]?.fail(true));
    await act(() => vi.advanceTimersByTimeAsync(3_100));
    await vi.waitFor(() =>
      expect(texts(result.current.state.entries)).toEqual(["message 1", "message 2"]),
    );
    expect(streams.all).toHaveLength(2);
  });

  it("reads the latest page again when the session file was rewritten under its cursor, and says why", async () => {
    serve({
      "GET /api/sessions/:id/transcript": ({ query }) =>
        query["after"] === undefined
          ? { ...PAGE, entries: [said(1), said(2)], next: "20:2:e2" }
          : {
              ...PAGE,
              above: 40,
              before: "900:40:e8",
              entries: [said(9)],
              lines: 41,
              next: "990:41:e9",
              reset: "entry e2 is no longer before byte 20",
            },
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() =>
      streams.all[0]?.emit("overlord", JSON.stringify({ reason: "lagged", type: "reset" })),
    );
    await waitFor(() => expect(texts(result.current.state.entries)).toEqual(["message 9"]), {
      timeout: 3_000,
    });
    expect(result.current.history).toMatchObject({
      above: 40,
      dropped: "entry e2 is no longer before byte 20",
      lines: 41,
      more: true,
    });
  });

  it("draws the page above first on load earlier, page after page, until the file's start", async () => {
    const calls = serve({
      "GET /api/sessions/:id/transcript": ({ query }) => {
        switch (query["before"]) {
          case undefined:
            return { ...PAGE, above: 20, before: "200:20:e2", entries: [said(3)], lines: 30 };
          case "200:20:e2":
            return { ...PAGE, above: 10, before: "100:10:e1", entries: [said(2)], lines: 20 };
          default:
            return { ...PAGE, entries: [said(1)], lines: 10 };
        }
      },
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
    expect(result.current.history).toMatchObject({ above: 20, lines: 30, more: true });
    act(() => result.current.loadEarlier());
    expect(result.current.history.loading).toBe(true);
    await waitFor(() => expect(result.current.state.entries).toHaveLength(2));
    act(() => result.current.loadEarlier());
    await waitFor(() => expect(result.current.state.entries).toHaveLength(3));
    expect(texts(result.current.state.entries)).toEqual(["message 1", "message 2", "message 3"]);
    // The file's total stays the latest read's: a page above says only where it starts.
    expect(result.current.history).toMatchObject({
      above: 0,
      lines: 30,
      loading: false,
      more: false,
    });
    expect(calls.map((c) => c.query["before"])).toEqual([undefined, "200:20:e2", "100:10:e1"]);
    act(() => result.current.loadEarlier());
    expect(calls).toHaveLength(3);
  });

  describe("history the user loaded earlier", () => {
    it("stays loaded while new turns arrive and the stream rejoins", async () => {
      servePages(() => 3);
      const { result } = renderHook(() =>
        useSessionEvents("Ann", "workspace", { conversations, depths }),
      );
      await waitFor(() => expect(streams.all).toHaveLength(1));
      act(() => result.current.loadEarlier());
      await waitFor(() => expect(result.current.state.entries).toHaveLength(2));
      act(() => streams.all[0]?.emit("entry", JSON.stringify(said(4)), "310:31:e4"));
      act(() =>
        streams.all[0]?.emit("overlord", JSON.stringify({ reason: "lagged", type: "reset" })),
      );
      await waitFor(() => expect(streams.all).toHaveLength(2), { timeout: 3_000 });
      expect(texts(result.current.state.entries)).toEqual(["message 2", "message 3", "message 4"]);
      expect(result.current.history).toMatchObject({ above: 10, more: true });
    });

    it("stays drawn after another session and back, reading only what came after it", async () => {
      const calls = servePages(() => 3);
      const { result, rerender } = renderHook(
        ({ session }) => useSessionEvents(session, "workspace", { conversations, depths }),
        { initialProps: { session: "Ann" } },
      );
      await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
      act(() => result.current.loadEarlier());
      await waitFor(() => expect(result.current.state.entries).toHaveLength(2));
      rerender({ session: "Bob" });
      await waitFor(() => expect(calls).toHaveLength(3));
      rerender({ session: "Ann" });
      // Drawn in the very render that names Ann again: no wait, no read of the latest page.
      expect(texts(result.current.state.entries)).toEqual(["message 2", "message 3"]);
      expect(result.current.loaded).toBe(true);
      expect(result.current.history).toMatchObject({ above: 10, loading: false, more: true });
      await waitFor(() => expect(calls).toHaveLength(4));
      expect(
        calls.map((c) => [c.path.split("/")[3], c.query["after"] ?? c.query["before"] ?? "latest"]),
      ).toEqual([
        ["Ann", "latest"],
        ["Ann", "200:20:e2"],
        ["Bob", "latest"],
        ["Ann", "300:30:e3"],
      ]);
      await waitFor(() => expect(streams.last().url).toContain("after=300%3A30%3Ae3"));
      expect(texts(result.current.state.entries)).toEqual(["message 2", "message 3"]);
    });

    it("is read again after a reload from the tab's store, down to the same line of a file that grew since", async () => {
      let pages = 3;
      const calls = servePages(() => pages);
      const first = renderHook(() =>
        useSessionEvents("Ann", "workspace", { conversations, depths }),
      );
      await waitFor(() => expect(first.result.current.state.entries).toHaveLength(1));
      act(() => first.result.current.loadEarlier());
      await waitFor(() => expect(first.result.current.state.entries).toHaveLength(2));
      first.unmount();
      pages = 5;
      calls.length = 0;
      // A reload: the tab's store stays, the page's conversations go.
      const reloaded = {
        conversations: createConversationCache(4),
        depths: createTranscriptDepths(tab),
      };
      const { result } = renderHook(() => useSessionEvents("Ann", "workspace", reloaded));
      await waitFor(() =>
        expect(texts(result.current.state.entries)).toEqual([
          "message 2",
          "message 3",
          "message 4",
          "message 5",
        ]),
      );
      expect(calls.map((c) => c.query["before"] ?? "latest")).toEqual([
        "latest",
        "400:40:e4",
        "300:30:e3",
        "200:20:e2",
      ]);
      expect(result.current.history).toMatchObject({ above: 10, loading: false, more: true });
    });

    it("is not read again for a conversation the user never loaded earlier, nor after it was forgotten", async () => {
      const calls = servePages(() => 3);
      depths.keep("workspace", "Ann", 0);
      depths.forget("workspace", "Ann");
      const { result } = renderHook(() =>
        useSessionEvents("Ann", "workspace", { conversations, depths }),
      );
      await waitFor(() => expect(texts(result.current.state.entries)).toEqual(["message 3"]));
      expect(calls).toHaveLength(1);
      expect(result.current.history.loading).toBe(false);
    });
  });

  it("says why the page above did not load, and keeps the conversation", async () => {
    serve({
      "GET /api/sessions/:id/transcript": ({ query }) =>
        query["before"] === undefined
          ? { ...PAGE, above: 5, before: "50:5:e1", entries: [said(2)], lines: 6 }
          : Response.json({ error: "overlordd is down" }, { status: 500 }),
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
    act(() => result.current.loadEarlier());
    await waitFor(() => expect(result.current.history.error).toBe("overlordd is down"));
    expect(result.current.history).toMatchObject({ loading: false, more: true });
    expect(texts(result.current.state.entries)).toEqual(["message 2"]);
  });

  it("reads the latest page again when the page above no longer fits the rewritten file", async () => {
    let rewritten = false;
    const calls = serve({
      "GET /api/sessions/:id/transcript": ({ query }) => {
        if (query["before"] !== undefined) {
          rewritten = true;
          return { ...PAGE, reset: "byte 50 does not start a line" };
        }
        return rewritten
          ? { ...PAGE, entries: [said(7)], next: "70:1:e7" }
          : { ...PAGE, above: 5, before: "50:5:e1", entries: [said(2)], lines: 6 };
      },
    });
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(result.current.state.entries).toHaveLength(1));
    act(() => result.current.loadEarlier());
    await waitFor(() => expect(texts(result.current.state.entries)).toEqual(["message 7"]));
    expect(calls.map((c) => c.query["after"] ?? c.query["before"] ?? "latest")).toEqual([
      "latest",
      "50:5:e1",
      "latest",
    ]);
    expect(result.current.history).toMatchObject({
      dropped: "byte 50 does not start a line",
      more: false,
    });
  });

  it("waits longer before each join that a reset ends at once, so a stream that keeps resetting is not reread in a loop", async () => {
    renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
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
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }),
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.all[0]?.emit("overlord", JSON.stringify({ type: "hello" })));
    expect(result.current.error).toBeNull();
    expect(quiet).toHaveBeenCalledOnce();
    quiet.mockRestore();
  });

  it("waits for a stopped session to run again instead of rejoining every few seconds", async () => {
    const { rerender } = renderHook(
      ({ running }) => useSessionEvents("Ann", "workspace", { conversations, depths }, running),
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
      const { result } = renderHook(() =>
        useSessionEvents("Ann", "workspace", { conversations, depths }, true),
      );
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
        ({ running }) => useSessionEvents("Ann", "workspace", { conversations, depths }, running),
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
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }, true),
    );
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
    const { result } = renderHook(() =>
      useSessionEvents("Ann", "workspace", { conversations, depths }, true),
    );
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.last().open());
    await waitFor(() => expect(result.current.connected).toBe(true));
    act(() => streams.last().fail());
    expect(result.current.connected).toBe(false);
    expect(streams.all).toHaveLength(1);
    expect(streams.last().closed).toBe(false);
    expect(calls).toHaveLength(1);
  });

  it("draws a conversation it left at once on return, then reads only the entries after the last one it drew", async () => {
    servePages(() => 3);
    const first = renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.last().emit("entry", JSON.stringify(said(4)), "310:31:e4"));
    await waitFor(() => expect(first.result.current.state.entries).toHaveLength(2));
    first.unmount();
    expect(streams.all[0]?.closed).toBe(true);
    const reads = serve({
      "GET /api/sessions/:id/transcript": () => ({
        ...page(3, 3),
        above: 31,
        before: null,
        entries: [said(5)],
        next: "320:32:e5",
      }),
    });
    const back = renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
    // The first render already holds the conversation, loaded: the chat draws it, never a skeleton.
    expect(texts(back.result.current.state.entries)).toEqual(["message 3", "message 4"]);
    expect(back.result.current.loaded).toBe(true);
    await waitFor(() =>
      expect(texts(back.result.current.state.entries)).toEqual([
        "message 3",
        "message 4",
        "message 5",
      ]),
    );
    // One read, of what came after the entry the stream last drew; nothing above it.
    expect(reads.map((c) => c.query["after"] ?? c.query["before"] ?? "latest")).toEqual([
      "310:31:e4",
    ]);
    expect(streams.all[1]?.url).toContain("after=320%3A32%3Ae5");
  });

  it("keeps the conversation when a route change mounts the session's chat anew before the old one leaves", async () => {
    servePages(() => 3);
    const view = render(createElement(AnnChat, { key: "home" }));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.last().emit("entry", JSON.stringify(said(4)), "310:31:e4"));
    await waitFor(() => expect(chat.current?.state.entries).toHaveLength(2));
    const reads = serve({
      "GET /api/sessions/:id/transcript": ({ query }) =>
        query["after"] === undefined
          ? page(3, 3)
          : { ...PAGE, above: 31, entries: [], lines: 31, next: query["after"] },
    });
    // The router renders the page anew while it navigates: the new chat renders while the old one still holds the
    // conversation, then in one commit the old one leaves (keeping it) and the new one mounts.
    view.rerender(createElement(AnnChat, { key: "remounted" }));
    expect(texts(chat.current?.state.entries ?? [])).toEqual(["message 3", "message 4"]);
    expect(chat.current?.loaded).toBe(true);
    // The new chat leaves at once, before its first read answers: the conversation stays kept.
    view.unmount();
    const back = renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
    expect(texts(back.result.current.state.entries)).toEqual(["message 3", "message 4"]);
    expect(back.result.current.loaded).toBe(true);
    await waitFor(() => expect(streams.all).toHaveLength(2));
    // Every read is of what came after the conversation drawn; none reads the latest page whole.
    expect(reads.map((c) => c.query["after"] ?? c.query["before"] ?? "latest")).toEqual(
      reads.map(() => "310:31:e4"),
    );
    expect(reads.length).toBeGreaterThan(0);
  });

  async function mountAheadOfCache() {
    servePages(() => 3);
    const first = renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    first.unmount();

    const view = render(createElement(AnnChat, { key: "home" }));
    expect(texts(chat.current?.state.entries ?? [])).toEqual(["message 3"]);
    await waitFor(() => expect(streams.all).toHaveLength(2));
    const previous = streams.last();
    act(() => previous.emit("entry", JSON.stringify(said(4)), "310:31:e4"));
    expect(texts(chat.current?.state.entries ?? [])).toEqual(["message 3", "message 4"]);
    // The old chat has drawn message 4, but only its cleanup will advance the cache.
    expect(conversations.conversation("workspace", "Ann")?.cursor).toBe("300:30:e3");
    return { previous, view };
  }

  it("draws the newer cached conversation before reading past it when a route remount renders from an older cache", async () => {
    const { previous, view } = await mountAheadOfCache();

    const reads = serve({
      "GET /api/sessions/:id/transcript": () => ({
        ...PAGE,
        above: 31,
        entries: [said(5)],
        lines: 32,
        next: "320:32:e5",
      }),
    });
    view.rerender(createElement(AnnChat, { key: "remounted" }));
    expect(previous.closed).toBe(true);
    expect(conversations.conversation("workspace", "Ann")?.cursor).toBe("310:31:e4");
    expect(chat.current?.loaded).toBe(true);
    expect(texts(chat.current?.state.entries ?? [])).toEqual(["message 3", "message 4"]);

    await waitFor(() =>
      expect(texts(chat.current?.state.entries ?? [])).toEqual([
        "message 3",
        "message 4",
        "message 5",
      ]),
    );
    expect(reads.map(({ query }) => query.after)).toEqual(["310:31:e4"]);
    expect(streams.all).toHaveLength(3);
    const remounted = streams.last();
    expect(new URL(remounted.url, "http://localhost").searchParams.get("after")).toBe("320:32:e5");
    expect(remounted.closed).toBe(false);

    view.unmount();
    expect(remounted.closed).toBe(true);
    const cached = conversations.conversation("workspace", "Ann");
    expect(cached?.cursor).toBe("320:32:e5");
    expect(texts(cached?.chat.entries ?? [])).toEqual(["message 3", "message 4", "message 5"]);
  });

  it("does not put an older conversation back in the cache when a remount is immediately removed", async () => {
    const { previous, view } = await mountAheadOfCache();

    // The layout update removes the new chat before its passive restoration can commit.
    view.rerender(createElement(RedirectingAnnChat));
    expect(previous.closed).toBe(true);
    const cached = conversations.conversation("workspace", "Ann");
    expect(cached?.cursor).toBe("310:31:e4");
    expect(texts(cached?.chat.entries ?? [])).toEqual(["message 3", "message 4"]);
  });

  it("reads the conversation whole on return after a reload left it unsettled", async () => {
    const calls = servePages(() => 3);
    const first = renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => first.result.current.reload());
    first.unmount();
    calls.length = 0;
    const back = renderHook(() => useSessionEvents("Ann", "workspace", { conversations, depths }));
    expect(back.result.current.loaded).toBe(false);
    expect(back.result.current.state.entries).toHaveLength(0);
    await waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]?.query).not.toHaveProperty("after");
    expect(calls[0]?.query).not.toHaveProperty("before");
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
      ({ session }) => useSessionEvents(session, "workspace", { conversations, depths }),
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
