// @vitest-environment jsdom
import type { AskJson, SessionStatus } from "@overlord/api/client/types.gen";
import { setPlatform } from "@overlord/api/platform";
import { fakeEventStreams } from "@overlord/api/testing/fakeEventStream";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { testPlatform } from "@overlord/api/testing/platform";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { beforeEach, describe, expect, it } from "vitest";
import { createConversationCache } from "./conversationCache";
import { createTranscriptDepths } from "./transcriptDepth";
import { useSessionChat } from "./useSessionChat";

const running: SessionStatus = {
  asks: [],
  compacting: false,
  context: null,
  main: false,
  profile: "worker",
  ready: true,
  running: true,
  session: "Ann",
  session_file: null,
  workspace: "/test/workspace",
  working: false,
};

/** A blocking form of Ann's: no call, so no card in her conversation. */
const FORM: AskJson = {
  call: null,
  created: null,
  html: "<form><p>Ship it?</p></form>",
  id: 1,
  session: "Ann",
  slug: null,
  urgent: null,
};
/** An ask whose call her conversation draws. */
const DRAWN: AskJson = { ...FORM, call: "c1", id: 2 };
/** An ask whose call her conversation does not hold. */
const LOST: AskJson = { ...FORM, call: "c9", id: 3 };

let streams = fakeEventStreams();

function routes(status: SessionStatus | null, asks: readonly AskJson[] = []) {
  serve({
    "GET /api/sessions/:id/status": () => status,
    "GET /api/sessions/:id/transcript": () => ({
      entries: [
        {
          at: 1,
          call: { id: "c1", name: "ask" },
          id: null,
          key: "ask:1",
          role: "ask",
          text: "<form/>",
          ts: null,
        },
      ],
      above: 0,
      before: null,
      lines: 0,
      next: "0",
      reset: null,
      session: "/sessions/ann.jsonl",
    }),
    "GET /api/snapshot": () => ({ ...fixture, asks }),
  });
}

function renderChat(session = "Ann") {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const wrapper = ({ children }: { readonly children: ReactNode }) =>
    createElement(QueryClientProvider, { client }, children);
  const depths = createTranscriptDepths({ read: () => null, write: () => false });
  const conversations = createConversationCache(4);
  return renderHook(
    () =>
      useSessionChat(session, "/test/workspace", {
        conversations,
        depths,
        predictions: false,
      }),
    { wrapper },
  );
}

beforeEach(() => {
  streams = fakeEventStreams();
  setPlatform(testPlatform({ openEventStream: streams.openEventStream }));
});

describe("useSessionChat's state of the session", () => {
  it("follows the process's own `working` while the stream is down, so a session in a turn never reads waiting", async () => {
    routes({ ...running, working: true });
    const { result } = renderChat();
    await waitFor(() => expect(result.current.state?.status).toBe("working"));
  });

  it("offers the composer a running turn while the stream is down, as the header says Working", async () => {
    routes({ ...running, working: true });
    const { result } = renderChat();
    await waitFor(() => expect(result.current.state?.status).toBe("working"));
    expect(result.current.chat.connected).toBe(false);
    expect(result.current.chat.state.busy).toBe(false);
    expect(result.current.busy).toBe(true);
  });

  it("offers no running turn to a session between turns", async () => {
    routes(running);
    const { result } = renderChat();
    await waitFor(() => expect(result.current.state?.status).toBe("between"));
    expect(result.current.busy).toBe(false);
  });

  it("reads between turns from a process that says it is not working, the stream down", async () => {
    routes(running);
    const { result } = renderChat();
    await waitFor(() => expect(result.current.chat.loaded).toBe(true));
    await waitFor(() => expect(result.current.state?.status).toBe("between"));
  });

  it("follows the stream once it is joined, before the status is read again", async () => {
    routes(running);
    const { result } = renderChat();
    await waitFor(() => expect(streams.all).toHaveLength(1));
    act(() => streams.last().open());
    act(() => streams.last().emit("agent", JSON.stringify({ type: "agent_start" }), "1.1"));
    await waitFor(() => expect(result.current.state?.status).toBe("working"));
  });

  it("names every profile for the explanation, a worker's too", async () => {
    routes(running);
    const { result } = renderChat();
    await waitFor(() => expect(result.current.profileName).toBe("Worker"));
    expect(result.current.profile).toBeNull();
  });
});

describe("useSessionChat's asks waiting on the owner", () => {
  it("are every ask of the session's, one its transcript holds too: no chat draws an ask", async () => {
    routes(running, [FORM, DRAWN, LOST, { ...FORM, id: 4, session: "Bob" }]);
    const { result } = renderChat();
    await waitFor(() => expect(result.current.ownerAsks.map((a) => a.id)).toEqual([1, 2, 3]));
  });

  it("are none for the main session, whose asks the home draws, nor for a stopped one", async () => {
    routes({ ...running, main: true, session: "Lead" }, [{ ...FORM, session: "Lead" }]);
    const main = renderChat("Lead");
    await waitFor(() => expect(main.result.current.state).not.toBeNull());
    await waitFor(() => expect(main.result.current.chat.loaded).toBe(true));
    expect(main.result.current.ownerAsks).toEqual([]);
    main.unmount();
    routes({ ...running, running: false }, [FORM]);
    const stopped = renderChat();
    await waitFor(() => expect(stopped.result.current.stopped).toBe(true));
    await waitFor(() => expect(stopped.result.current.state).not.toBeNull());
    expect(stopped.result.current.ownerAsks).toEqual([]);
  });
});
