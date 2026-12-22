import type { SessionStatus } from "@overlord/api/client/types.gen";
import { type Call, type Handler, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { initial } from "@overlord/core/chat/fold";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { DockProvider } from "@/features/dock/DockProvider";
import { FakeEventSource } from "@/test/fakeEventSource";
import { stubMatchMedia } from "@/test/matchMedia";
import { SessionChat } from "./SessionChat";
import { conversations } from "./transcriptDepths";

const PROJECT = "/test/workspace";

const running: SessionStatus = {
  asks: [],
  compacting: false,
  context: null,
  main: false,
  profile: null,
  ready: true,
  running: true,
  session: "Ann",
  session_file: null,
  workspace: PROJECT,
  working: false,
};

/** What `POST /api/sessions/:id/prompt` answers: a test holds or refuses it. */
let onPrompt: Handler = () => ({ prompted: true, session: "Ann" });
let calls: Call[] = [];
/** What `POST /api/sessions/:id/composer-prediction` answers a subscribe: the offer omp holds now. */
let heldOffer: string[] | null = null;
/** What `GET /api/snapshot` answers: the fixture, or a test's patch of it. */
let snapshot: unknown = fixture;

/** One drawn message of the conversation the transcript route answers. */
function said(role: "user" | "assistant", key: string, text: string) {
  return { at: null, id: null, key, role, text, ts: null };
}

const QUOTE = said("assistant", "assistant:1", "A reply to quote.");
let conversation = [QUOTE];

beforeEach(() => {
  conversation = [QUOTE];
  onPrompt = () => ({ prompted: true, session: "Ann" });
  heldOffer = null;
  snapshot = fixture;
  localStorage.clear();
  calls = serve({
    "POST /api/sessions/:id/composer-prediction": () => ({ choices: heldOffer, supported: true }),
    "POST /api/sessions/:id/prompt": (received) => onPrompt(received),
    "POST /api/sessions/:id/queued/deliver": () => ({ delivered: true, session: "Ann" }),
    "GET /api/sessions": () => [],
    "GET /api/sessions/:id/commands": () => ({ commands: [] }),
    "GET /api/sessions/:id/files": () => ({ files: [] }),
    "GET /api/sessions/:id/status": ({ params }) => ({ ...running, session: params.id }),
    "GET /api/sessions/:id/thinking": () => ({
      current: "low",
      levels: ["off", "low"],
      model: null,
    }),
    // Nothing is written after the cursor a read names: the conversation is the latest page.
    "GET /api/sessions/:id/transcript": ({ query }) => ({
      entries: query["after"] === undefined ? conversation : [],
      above: 0,
      before: null,
      lines: 0,
      next: "0",
      reset: null,
      session: "/sessions/ann.jsonl",
    }),
    "GET /api/sessions/:id/tree": () => ({
      leafId: "a2",
      nodes: [
        {
          id: "u1",
          message: { content: "first question", role: "user", timestamp: 1 },
          parentId: null,
        },
        {
          id: "a1",
          message: { content: "first answer", role: "assistant", timestamp: 2 },
          parentId: "u1",
        },
        {
          id: "u2",
          message: { content: "second question", role: "user", timestamp: 3 },
          parentId: "a1",
        },
        {
          id: "a2",
          message: { content: "second answer", role: "assistant", timestamp: 4 },
          parentId: "u2",
        },
      ],
    }),
    "POST /api/sessions/:id/tree/navigate": () => {
      // The agent moved to before "second question": the transcript now ends at the first answer.
      conversation = conversation.slice(0, 2);
      return { cancelled: false, editorText: "second question" };
    },
    "GET /api/settings": () => ({ rows: [], sections: [], tabs: [] }),
    "GET /api/snapshot": () => snapshot,
  });
});

/** The chat of Ann, with a button that moves it to Bob's: the page keeps the chat mounted across the move. */
function Page() {
  const [session, setSession] = useState("Ann");
  return (
    <SidebarProvider>
      <button onClick={() => setSession("Bob")} type="button">
        Go to Bob
      </button>
      <SessionChat project={PROJECT} session={session} />
    </SidebarProvider>
  );
}

function renderChat() {
  const root = createRootRoute({ component: Page });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

afterEach(() => {
  Reflect.deleteProperty(Range.prototype, "getBoundingClientRect");
  document.getSelection()?.removeAllRanges();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function messageBox(): Promise<HTMLTextAreaElement> {
  const box = await screen.findByRole("combobox", { name: "Message" });
  if (!(box instanceof HTMLTextAreaElement)) {
    throw new Error("the composer has no textarea");
  }
  return box;
}

describe("SessionChat", () => {
  it("draws a conversation it showed before at once on return, no skeleton, reading only what came after it", async () => {
    const first = renderChat();
    expect(await screen.findByText("A reply to quote.")).toBeTruthy();
    await waitFor(() => expect(FakeEventSource.all.length).toBeGreaterThan(0));
    first.unmount();
    const transcriptReads = () =>
      calls.filter((c) => c.method === "GET" && c.path.endsWith("/transcript"));
    expect(transcriptReads().map((c) => c.query["after"] ?? "latest")).toEqual(["latest"]);
    renderChat();
    // The route's first render: the conversation is drawn before any read answers.
    await screen.findByRole("log", { name: "Conversation" });
    expect(screen.getByText("A reply to quote.")).toBeTruthy();
    expect(screen.queryByRole("status", { name: "Loading the conversation" })).toBeNull();
    await waitFor(() => expect(transcriptReads()).toHaveLength(2));
    expect(transcriptReads()[1]?.query["after"]).toBe("0");
  });

  it("starts another session's chat with an empty message box", async () => {
    renderChat();
    await userEvent.type(await messageBox(), "a draft for Ann");
    expect((await messageBox()).value).toBe("a draft for Ann");
    await userEvent.click(screen.getByRole("button", { name: "Go to Bob" }));
    await waitFor(async () => expect((await messageBox()).value).toBe(""));
    expect(screen.getByRole("heading", { name: "Bob" })).toBeTruthy();
  });

  it("requires a fresh Stop and send confirmation after switching to a session with the same queued text", async () => {
    const message = "Send the update";
    for (const session of ["Ann", "Bob"]) {
      conversations.keep(PROJECT, session, {
        chat: { ...initial([]), queue: { followUp: [message], steering: [] } },
        cursor: "0",
        page: { above: 0, before: null, dropped: null, lines: 0 },
      });
    }
    renderChat();
    const user = userEvent.setup();
    const stop = { name: `Stop and send: ${message}` };
    const again = { name: `Press again to stop the turn and send: ${message}` };
    await user.click(await screen.findByRole("button", stop));
    expect(screen.getByRole("button", again)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Go to Bob" }));

    await user.click(screen.queryByRole("button", stop) ?? screen.getByRole("button", again));
    const deliveries = () => calls.filter((call) => call.path.endsWith("/queued/deliver"));
    expect(deliveries()).toHaveLength(0);
    await user.click(screen.getByRole("button", again));
    await waitFor(() =>
      expect(deliveries().map((call) => call.path)).toEqual(["/api/sessions/Bob/queued/deliver"]),
    );
  });

  it("rewinding to an earlier message draws the conversation up to it and puts that message back in the box", async () => {
    conversation = [
      said("user", "user:1", "first question"),
      said("assistant", "assistant:2", "first answer"),
      said("user", "user:3", "second question"),
      said("assistant", "assistant:4", "second answer"),
    ];
    renderChat();
    expect(await screen.findByText("second answer")).toBeTruthy();
    const user = userEvent.setup();
    await user.type(await messageBox(), "/tree{Enter}");
    await user.click(await screen.findByRole("button", { name: /second question/u }));
    await waitFor(() => expect(screen.queryByText("second answer")).toBeNull());
    expect(screen.queryByText("second question", { selector: "p, div, span" })).toBeNull();
    expect(screen.getByText("first answer")).toBeTruthy();
    await waitFor(async () => expect((await messageBox()).value).toBe("second question"));
  });

  it("drops the excerpts cited in one session's chat when it moves to another's", async () => {
    // jsdom lays nothing out: every box is the view, and the selection sits inside it.
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue(
      new DOMRect(0, 0, 600, 400),
    );
    Object.defineProperty(Range.prototype, "getBoundingClientRect", {
      configurable: true,
      value: () => new DOMRect(100, 100, 80, 20),
    });
    renderChat();
    const reply = (await screen.findByText("A reply to quote.")).firstChild;
    if (!(reply instanceof Text)) {
      throw new Error("the reply has no text");
    }
    act(() => {
      document.getSelection()?.setBaseAndExtent(reply, 0, reply, 7);
      document.dispatchEvent(new Event("selectionchange"));
    });
    await userEvent.click(await screen.findByRole("button", { name: "Cite" }));
    expect(screen.getByRole("list", { name: "Cited in the next message" }).textContent).toContain(
      "A reply",
    );
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
    await waitFor(() =>
      expect(document.activeElement).toBe(
        screen.getByRole("textbox", { name: /Your note on the citation of/u }),
      ),
    );
    await userEvent.click(screen.getByRole("button", { name: "Go to Bob" }));
    await waitFor(() =>
      expect(screen.queryByRole("list", { name: "Cited in the next message" })).toBeNull(),
    );
  });

  describe("omp's proposed next message", () => {
    const predictions = () => calls.filter((c) => c.path.endsWith("/composer-prediction"));

    async function openStream(): Promise<FakeEventSource> {
      await waitFor(() => expect(FakeEventSource.all.length).toBeGreaterThan(0));
      const source = FakeEventSource.last();
      act(() => source.open());
      return source;
    }

    it("subscribes when the stream opens, draws the offer it answers, and Tab inserts it for the user to send", async () => {
      heldOffer = ["run the tests"];
      renderChat();
      await openStream();
      expect(await screen.findByText("run the tests")).toBeTruthy();
      expect(predictions()[0]?.body).toEqual({ event: "subscribe" });
      await waitFor(() =>
        expect(predictions().map((c) => c.body)).toContainEqual({ event: "shown" }),
      );
      const user = userEvent.setup();
      (await messageBox()).focus();
      await user.keyboard("{Tab}");
      expect((await messageBox()).value).toBe("run the tests");
      await waitFor(() =>
        expect(predictions().map((c) => c.body)).toContainEqual({ event: "accepted", rank: 0 }),
      );
      expect(calls.filter((c) => c.path.endsWith("/prompt"))).toEqual([]);
    });

    it("follows the stream: an offer after a turn appears, and the next turn's start retires it", async () => {
      renderChat();
      const source = await openStream();
      const frame = (data: object, id: string) =>
        act(() => source.emit("agent", JSON.stringify(data), id));
      frame({ choices: ["show the diff"], type: "composer_prediction" }, "1.1");
      expect(await screen.findByText("show the diff")).toBeTruthy();
      frame({ type: "agent_start" }, "1.2");
      await waitFor(() => expect(screen.queryByText("show the diff")).toBeNull());
    });

    it("is never asked for when the user turned the proposal off in Reading", async () => {
      localStorage.setItem("overlord-reading", JSON.stringify({ suggest: "off" }));
      heldOffer = ["run the tests"];
      renderChat();
      const source = await openStream();
      act(() =>
        source.emit(
          "agent",
          JSON.stringify({ choices: ["show the diff"], type: "composer_prediction" }),
          "1.1",
        ),
      );
      await messageBox();
      await act(async () => undefined);
      expect(predictions()).toEqual([]);
      expect(screen.queryByText("run the tests")).toBeNull();
      expect(screen.queryByText("show the diff")).toBeNull();
    });
  });

  describe("a message sent", () => {
    const prompts = () => calls.filter((c) => c.method === "POST" && c.path.endsWith("/prompt"));

    /** The conversation's stream, once joined and open. */
    async function stream(): Promise<FakeEventSource> {
      await waitFor(() => expect(FakeEventSource.all.length).toBeGreaterThan(0));
      const source = FakeEventSource.last();
      act(() => source.open());
      return source;
    }

    const userMessage = (text: string, timestamp: number) => ({
      message: { content: [{ text, type: "text" }], role: "user", timestamp },
      messageId: `msg-${timestamp}`,
      type: "message_start",
    });

    it("shows in the conversation and empties the box before the prompt lands, then is not drawn twice once echoed", async () => {
      let land: () => void = () => undefined;
      onPrompt = () =>
        new Promise((resolve) => {
          land = () => resolve({ prompted: true, session: "Ann" });
        });
      renderChat();
      const source = await stream();
      const user = userEvent.setup();
      await user.type(await messageBox(), "Implement it now{Enter}");
      expect((await messageBox()).value).toBe("");
      expect(screen.getByText("Implement it now")).toBeTruthy();
      expect(prompts()).toHaveLength(1);
      await act(async () => land());
      expect(screen.getAllByText("Implement it now")).toHaveLength(1);
      act(() => source.emit("agent", JSON.stringify(userMessage("Implement it now", 5)), "1.1"));
      await waitFor(() => expect(screen.getAllByText("Implement it now")).toHaveLength(1));
      const entry = {
        at: 5,
        id: null,
        key: "user:5",
        role: "user",
        text: "Implement it now",
        ts: null,
      };
      act(() => source.emit("entry", JSON.stringify(entry), "2.1"));
      expect(screen.getAllByText("Implement it now")).toHaveLength(1);
    });

    it("says why a refused one was not sent and sends it again on Retry, drawing it once", async () => {
      onPrompt = () => Response.json({ error: "Ann is starting" }, { status: 409 });
      renderChat();
      await stream();
      const user = userEvent.setup();
      await user.type(await messageBox(), "Try me{Enter}");
      const alert = await screen.findByText(/Not sent:/u);
      expect(alert.textContent).toContain("Ann is starting");
      expect(screen.getAllByText("Try me")).toHaveLength(1);
      onPrompt = () => ({ prompted: true, session: "Ann" });
      await user.click(screen.getByRole("button", { name: "Retry" }));
      await waitFor(() => expect(prompts()).toHaveLength(2));
      expect(prompts()[1]?.body).toEqual({ message: "Try me" });
      await waitFor(() => expect(screen.queryByText(/Not sent:/u)).toBeNull());
      expect(screen.getAllByText("Try me")).toHaveLength(1);
    });

    it("does not deliver a refused Stop & send, but delivers an admitted one", async () => {
      onPrompt = () => Response.json({ error: "Cannot steer the running turn" }, { status: 409 });
      renderChat();
      const source = await stream();
      act(() => source.emit("agent", JSON.stringify({ type: "agent_start" }), "1.1"));
      const user = userEvent.setup();
      const input = await messageBox();
      await user.type(input, "Rejected steer");
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      await user.click(screen.getByRole("button", { name: "Stop & send" }));
      expect((await screen.findByText(/Not sent:/u)).textContent).toContain(
        "Cannot steer the running turn",
      );
      expect(screen.getByText("Rejected steer")).toBeTruthy();

      onPrompt = () => ({ prompted: true, session: "Ann" });
      await user.type(input, "Accepted steer");
      await user.click(screen.getByRole("radio", { name: /^Stop & send:/u }));
      await user.click(screen.getByRole("button", { name: "Stop & send" }));
      const deliveries = () => calls.filter((call) => call.path.endsWith("/queued/deliver"));
      await waitFor(() =>
        expect(deliveries().map((call) => call.body)).toEqual([
          { message: "Accepted steer", queue: "steering" },
        ]),
      );
      expect(calls.some((call) => call.path.endsWith("/abort"))).toBe(false);
    });

    it("can be dropped once refused", async () => {
      onPrompt = () => Response.json({ error: "no" }, { status: 409 });
      renderChat();
      await stream();
      const user = userEvent.setup();
      await user.type(await messageBox(), "Never mind{Enter}");
      await user.click(await screen.findByRole("button", { name: "Dismiss" }));
      expect(screen.queryByText("Never mind")).toBeNull();
    });

    it("into a running turn waits in the queue, not in the conversation, until the agent lists it", async () => {
      renderChat();
      const source = await stream();
      act(() => source.emit("agent", JSON.stringify({ type: "agent_start" }), "1.1"));
      const user = userEvent.setup();
      await user.type(await messageBox(), "Use https{Enter}");
      expect(prompts()[0]?.body).toEqual({ message: "Use https", streamingBehavior: "followUp" });
      const queued = await screen.findByRole("region", { name: "Queued messages" });
      expect(queued.textContent).toContain("Use https");
      expect(screen.getAllByText("Use https")).toHaveLength(1);
      act(() =>
        source.emit(
          "agent",
          JSON.stringify({ followUp: ["Use https"], steering: [], type: "queue_update" }),
          "1.2",
        ),
      );
      expect(queued.textContent).not.toContain("Sending");
      expect(screen.getAllByText("Use https")).toHaveLength(1);
    });
  });
});

describe("a node session's chat", () => {
  const onNode = () => ({
    ...fixture,
    status: {
      ...fixture.status,
      sessions: fixture.status.sessions.map((s) =>
        s.name === "Ann"
          ? {
              ...s,
              node: {
                load_at: "2027-01-15T08:00:08Z",
                load_average: 0.42,
                name: "laptop-work",
                online: false,
                parked: "silent",
                parked_since: "2027-01-15T08:00:10Z",
              },
            }
          : s,
      ),
    },
  });

  it("names its node in the head, node asleep while its node is silent; another session's chat names none", async () => {
    snapshot = onNode();
    renderChat();
    const badge = (await screen.findByText("laptop-work")).closest("[data-slot=node-badge]");
    expect(badge?.textContent).toBe("Runs on node laptop-worknode asleep");
    await userEvent.click(screen.getByRole("button", { name: "Go to Bob" }));
    await waitFor(() => expect(document.querySelector("[data-slot=node-badge]")).toBeNull());
  });

  it("on a phone, where the head holds the state's chip alone, names its node in the chip's explanation", async () => {
    stubMatchMedia(true);
    snapshot = onNode();
    renderChat();
    // The fixture holds an ask of Ann's: the chip says so.
    const chip = await screen.findByRole("button", { name: /^Waits on you/u });
    expect(document.querySelector("[data-slot=node-badge]")).toBeNull();
    await userEvent.click(chip);
    const line = await screen.findByText(/laptop-work/u);
    expect(line.closest("[data-slot=popover-content]")).not.toBeNull();
    expect(line.closest("[data-slot=ticket-node]")?.textContent).toMatch(/asleep/u);
  });
});

/** The main session's own chat (`/sessions/Lead`): the dock names Lead the main session, as the shell does. */
function renderMainChat() {
  const root = createRootRoute({
    component: () => (
      <SidebarProvider>
        <DockProvider main="Lead" project={PROJECT}>
          <SessionChat project={PROJECT} session="Lead" />
        </DockProvider>
      </SidebarProvider>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/sessions/Lead"] }),
    routeTree: root,
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

describe("the main session's own chat", () => {
  for (const phone of [true, false]) {
    it(`${phone ? "on a phone" : "at the desk"} puts nothing between the thread and the message box but the queue`, async () => {
      stubMatchMedia(phone);
      renderMainChat();
      const box = await screen.findByRole("combobox", { name: "Message" });
      // The fixture holds one open ask, Ann's, and stalled sessions: they wait in the Brief, not over the composer.
      const column = box.closest(".chat-column");
      if (!(column instanceof HTMLElement)) {
        throw new Error("the message box has no chat column");
      }
      const strays = [...column.children].filter(
        (child) => !child.contains(box) && child.getAttribute("data-slot") !== "chat-queue",
      );
      expect(strays.map((s) => s.outerHTML.slice(0, 80))).toEqual([]);
      expect(screen.queryByText("Ship it?")).toBeNull();
      expect(screen.queryByRole("region", { name: /needs you/iu })).toBeNull();
    });
  }
});
