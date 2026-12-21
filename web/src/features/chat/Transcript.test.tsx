import type { TranscriptEntry } from "@overlord/api/events";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import { initial } from "@overlord/core/chat/fold";
import { FIRST_ROW_PX, type HeldWindow } from "@overlord/core/chat/transcriptWindow";
import { HELD_WHOLE, type History } from "@overlord/core/chat/useSessionEvents";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useMemo, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { lensDocumentOf } from "@/test/lensFrame";
import { replyAbove, Transcript } from "./Transcript";
import { revealRow } from "./useTranscriptWindow";

const SESSION = "SpongyTesla";

/** The session's status, which the chat reads for its context share (and its running-compaction row). */
const STATUS = {
  asks: [],
  compacting: false,
  context: { percent: 31, tokens: 62_000, window: 200_000 },
  main: false,
  profile: "worker",
  ready: true,
  running: true,
  session: SESSION,
  session_file: "s",
  workspace: "/p",
  working: false,
} as const;

/** A log whose first page holds only the end, and whose page above lands when asked. */
function Landing() {
  const [page, setPage] = useState({
    entries: ENTRIES,
    history: { ...HELD_WHOLE, more: true } as History,
  });
  const state = useMemo(() => initial(page.entries), [page.entries]);
  return (
    <Transcript
      details={false}
      dismiss={() => undefined}
      empty=""
      history={page.history}
      loadEarlier={() =>
        setPage({
          entries: [...ABOVE_PAGE.toReversed(), ...ENTRIES],
          history: { ...HELD_WHOLE, above: 900, lines: 1_000 },
        })
      }
      loading={false}
      project="/p"
      resend={() => undefined}
      sends={0}
      sent={[]}
      session={SESSION}
      state={state}
    />
  );
}

/** The workspace's sessions: Lead's omp answers `agent://75372`. */
beforeEach(() => {
  serve({
    [`GET /api/sessions/${SESSION}/status`]: () => STATUS,
    "GET /api/sessions": () => [
      {
        main: true,
        pid: 75_372,
        profile: "lead",
        running: true,
        session: "Lead",
        ticket: null,
        working: false,
      },
      {
        main: false,
        pid: 80_111,
        profile: "worker",
        running: true,
        session: SESSION,
        ticket: "fix",
        working: false,
      },
    ],
  });
});
const AT = Date.UTC(2026, 11, 1, 9, 30);

function entry(over: Partial<TranscriptEntry> & Pick<TranscriptEntry, "role" | "text">) {
  const at = over.at ?? AT;
  return { at, id: `${over.role}-${at}`, key: `${over.role}:${at}`, ts: null, ...over };
}

/** A user's question; the session's turn opening with its thinking and a call, then its reply; a turn that is a reply. */
const ENTRIES: TranscriptEntry[] = [
  entry({ at: AT - 1_000, role: "user", text: "Is the queue moving?" }),
  entry({ at: AT, role: "thinking", text: "Check the queue." }),
  entry({ at: AT + 1_000, call: { id: "c1", name: "bash" }, role: "tool", text: "bash: ls" }),
  entry({ at: AT + 2_000, call: { id: "c1", name: "bash" }, role: "result", text: "ok" }),
  entry({ at: AT + 30_000, role: "assistant", text: "It is moving." }),
  entry({ at: AT + 60_000, role: "user", text: "And the review?" }),
  entry({ at: AT + 90_000, role: "assistant", text: "Approved." }),
];

/** The user's messages of the page above the "lands above" case reads: three turns, each one row. */
const ABOVE_PAGE: TranscriptEntry[] = [1, 2, 3].map((n) =>
  entry({ at: AT - 100_000 * n, role: "user", text: `Earlier question ${n}` }),
);

async function renderTranscript(
  entries: TranscriptEntry[] = ENTRIES,
  history: History = HELD_WHOLE,
  loadEarlier: () => void = () => undefined,
): Promise<HTMLElement> {
  const root = createRootRoute();
  const page = createRoute({
    component: () => (
      <Transcript
        session={SESSION}
        details={false}
        dismiss={() => undefined}
        history={history}
        loadEarlier={loadEarlier}
        loading={false}
        empty="Write below to start the conversation."
        project="/p"
        resend={() => undefined}
        sends={0}
        sent={[]}
        state={initial(entries)}
      />
    ),
    getParentRoute: () => root,
    path: "/",
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root.addChildren([page]),
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return screen.findByRole("log");
}

/** The `<time>` stamping `at`, if one is drawn. */
function stamp(log: HTMLElement, at: number): Element | null {
  return log.querySelector(`time[datetime="${new Date(at).toISOString()}"]`);
}

describe("a session's turn", () => {
  it("draws no header of its own: no mark, no name line, the page's header already says who", async () => {
    const log = await renderTranscript();
    await within(log).findByText("It is moving.");
    expect(within(log).queryByText("ST")).toBeNull();
    // Screen readers still hear who said each reply, in its hidden line; nothing visible names the session.
    expect(within(log).queryByText(SESSION)).toBeNull();
  });

  it("puts its start on its first group's line, and on its reply when the turn opens with one", async () => {
    const log = await renderTranscript();
    await within(log).findByText(/^Worked for/u);
    // The line's row: the group's toggle, then the time column.
    expect(stamp(log, AT)?.parentElement?.parentElement?.textContent).toMatch(/^Worked for 30s/u);
    expect(stamp(log, AT + 90_000)).not.toBeNull();
    // A reply inside a turn that opened with a group draws no time of its own.
    expect(stamp(log, AT + 30_000)).toBeNull();
  });
});

/** Two turns, each opening with a group of thinking and a call. */
const TWO_GROUPS: TranscriptEntry[] = [
  entry({ at: AT, role: "user", text: "First?" }),
  entry({ at: AT + 1_000, role: "thinking", text: "Looking." }),
  entry({ at: AT + 2_000, call: { id: "c1", name: "bash" }, role: "tool", text: "bash: ls" }),
  entry({ at: AT + 3_000, call: { id: "c1", name: "bash" }, role: "result", text: "ok" }),
  entry({ at: AT + 30_000, role: "assistant", text: "One." }),
  entry({ at: AT + 60_000, role: "user", text: "Second?" }),
  entry({ at: AT + 61_000, role: "thinking", text: "Looking again." }),
  entry({ at: AT + 62_000, call: { id: "c2", name: "bash" }, role: "tool", text: "bash: pwd" }),
  entry({ at: AT + 63_000, call: { id: "c2", name: "bash" }, role: "result", text: "ok" }),
  entry({ at: AT + 90_000, role: "assistant", text: "Two." }),
];

/** The transcript with the page's Details switch beside it. */
function Details() {
  const [details, setDetails] = useState(false);
  return (
    <>
      <button onClick={() => setDetails((on) => !on)} type="button">
        Details
      </button>
      <Transcript
        session={SESSION}
        details={details}
        dismiss={() => undefined}
        history={HELD_WHOLE}
        loadEarlier={() => undefined}
        loading={false}
        empty=""
        project="/p"
        resend={() => undefined}
        sends={0}
        sent={[]}
        state={initial(TWO_GROUPS)}
      />
    </>
  );
}

describe("a log that holds only the latest part of the conversation", () => {
  it("offers the page above, and reads it when asked", async () => {
    const loadEarlier = vi.fn();
    await renderTranscript(
      ENTRIES,
      { ...HELD_WHOLE, above: 900, lines: 1_000, more: true },
      loadEarlier,
    );
    await userEvent.click(screen.getByRole("button", { name: "Load earlier messages" }));
    expect(loadEarlier).toHaveBeenCalledOnce();
  });

  it("is no empty conversation while a page above it may hold messages", async () => {
    await renderTranscript([], { ...HELD_WHOLE, above: 900, lines: 1_000, more: true });
    expect(screen.queryByText("No messages yet")).toBeNull();
    expect(screen.getByRole("button", { name: "Load earlier messages" })).toBeTruthy();
  });

  it("says it was read again when the session file changed under it, and why the page above did not load", async () => {
    await renderTranscript(ENTRIES, {
      ...HELD_WHOLE,
      dropped: "entry e2 is no longer before byte 20",
      error: "overlordd is down",
      more: true,
    });
    expect(
      screen.getByText(
        "The session file changed, so the conversation was read again from its latest messages.",
      ),
    ).toBeTruthy();
    expect(screen.getByText("Earlier messages didn't load: overlordd is down")).toBeTruthy();
  });

  it("says it was read again when the session file changed, even with nothing left to ask for", async () => {
    await renderTranscript(ENTRIES, {
      ...HELD_WHOLE,
      dropped: "the file shrank below the cursor (2 < 20)",
    });
    expect(screen.getByText(/The session file changed/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Load earlier messages" })).toBeNull();
  });

  it("draws nothing above a conversation it holds whole", async () => {
    await renderTranscript();
    expect(screen.queryByRole("button", { name: "Load earlier messages" })).toBeNull();
  });

  it("keeps the row the reader was looking at where it was when a page lands above", async () => {
    // jsdom lays nothing out: every turn counts at `FIRST_ROW_PX`, so the three turns landing above push the reader's
    // row down by three of them, and the log takes that out of its scroll.
    const root = createRootRoute();
    const page = createRoute({ component: Landing, getParentRoute: () => root, path: "/" });
    render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <RouterProvider
          router={createRouter({
            history: createMemoryHistory({ initialEntries: ["/"] }),
            routeTree: root.addChildren([page]),
          })}
        />
      </QueryClientProvider>,
    );
    const log = await screen.findByRole("log");
    await userEvent.click(screen.getByRole("button", { name: "Load earlier messages" }));
    await screen.findByText("Earlier question 1");
    expect(log.scrollTop).toBe(3 * FIRST_ROW_PX);
  });
});

describe("a long conversation", () => {
  /** `count` turns, a question and its answer in turn: one row each. */
  const long = (count: number) =>
    Array.from({ length: count }, (_, i) =>
      entry({
        at: AT + i * 1_000,
        role: i % 2 === 0 ? "user" : "assistant",
        text: `Line ${i}`,
      }),
    );

  function renderAt(
    entries: TranscriptEntry[],
    place: {
      top: () => number | null;
      keep: (top: number | null) => void;
      held: HeldWindow;
    },
  ) {
    const root = createRootRoute();
    const page = createRoute({
      component: () => (
        <Transcript
          details={false}
          dismiss={() => undefined}
          empty=""
          history={HELD_WHOLE}
          loadEarlier={() => undefined}
          loading={false}
          place={place}
          project="/p"
          resend={() => undefined}
          sends={0}
          sent={[]}
          session={SESSION}
          state={initial(entries)}
        />
      ),
      getParentRoute: () => root,
      path: "/",
    });
    return render(
      <QueryClientProvider
        client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
      >
        <RouterProvider
          router={createRouter({
            history: createMemoryHistory({ initialEntries: ["/"] }),
            routeTree: root.addChildren([page]),
          })}
        />
      </QueryClientProvider>,
    );
  }

  const fresh = (): HeldWindow => ({ anchor: null, heights: new Map() });

  /** The log is 800 px tall over `content` px of rows: jsdom lays nothing out. */
  function sized(content: number) {
    const log = (el: Element) => el.getAttribute("role") === "log";
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return log(this) ? 800 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(function (
      this: HTMLElement,
    ) {
      return log(this) ? content : 0;
    });
  }

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("draws only the turns near the view, its end when it follows it", async () => {
    renderAt(long(600), { held: fresh(), keep: () => undefined, top: () => null });
    await screen.findByText("Line 599");
    const drawn = document.querySelectorAll("[data-window-row]").length;
    expect(drawn).toBeGreaterThan(0);
    expect(drawn).toBeLessThan(100);
    expect(screen.queryByText("Line 0")).toBeNull();
  });

  it("opens again where the reader left it, the same turns drawn, and hands back that place", async () => {
    // Every turn measured at 100 px before: the reader left the view 30 000 px down, on turn 300.
    sized(60_000);
    const entries = long(600);
    const held: HeldWindow = {
      anchor: null,
      heights: new Map(entries.map((e) => [`${e.key}:${e.role}::0`, 100] as const)),
    };
    const kept: (number | null)[] = [];
    const first = renderAt(entries, { held, keep: (top) => kept.push(top), top: () => 30_000 });
    const log = await screen.findByRole("log");
    expect(log.scrollTop).toBe(30_000);
    expect(screen.getByText("Line 300")).toBeTruthy();
    expect(screen.queryByText("Line 599")).toBeNull();
    expect(screen.queryByText("Line 0")).toBeNull();
    first.unmount();
    expect(kept).toEqual([30_000]);

    renderAt(entries, { held, keep: (top) => kept.push(top), top: () => kept[0] ?? null });
    const again = await screen.findByRole("log");
    expect(again.scrollTop).toBe(30_000);
    expect(screen.getByText("Line 300")).toBeTruthy();
  });

  it("opens again on the row the reader read, though the rows above it were measured anew meanwhile", async () => {
    // The reader left on turn 300, 30 000 px down; the turns above it then measured 50 px taller each (another width).
    sized(60_000);
    const entries = long(600);
    const held: HeldWindow = {
      anchor: null,
      heights: new Map(entries.map((e) => [`${e.key}:${e.role}::0`, 100] as const)),
    };
    const kept: (number | null)[] = [];
    const first = renderAt(entries, { held, keep: (top) => kept.push(top), top: () => 30_000 });
    await screen.findByText("Line 300");
    first.unmount();
    expect(held.anchor).toEqual({ key: `${entries[300]?.key}:user::0`, offset: 0 });
    for (const e of entries.slice(0, 300)) {
      held.heights.set(`${e.key}:${e.role}::0`, 150);
    }
    renderAt(entries, { held, keep: (top) => kept.push(top), top: () => kept[0] ?? null });
    const log = await screen.findByRole("log");
    expect(log.scrollTop).toBe(45_000);
    expect(screen.getByText("Line 300")).toBeTruthy();
  });

  it("draws a cited turn the window left out, and scrolls to it", async () => {
    renderAt(long(600), { held: fresh(), keep: () => undefined, top: () => null });
    await screen.findByText("Line 599");
    expect(screen.queryByText("Line 2")).toBeNull();
    let row: HTMLElement | null = null;
    act(() => {
      row = revealRow("data-cite-key", `user:${AT + 2_000}`);
    });
    expect(row).not.toBeNull();
    expect(screen.getByText("Line 2")).toBeTruthy();
  });
});

describe("a session's chat lenses", () => {
  const lensEntry = (call: string, at: number) =>
    entry({
      at,
      call: { id: call, name: "mcp__overlord_lens_set" },
      lens: { id: "release", title: "Ship the release?" },
      role: "lens",
      text: "Ship the release?",
    });

  it("draw the lens live in the flow, and an earlier entry of the same id as replaced", async () => {
    serve({
      [`GET /api/sessions/${SESSION}/status`]: () => STATUS,
      "GET /api/snapshot": () => snapshotFixture,
      "GET /api/egress": () => ({ hosts: [], secrets: [] }),
      "GET /api/lenses/:id": () => ({
        actions: [],
        question: null,
        html: "<p>Ready to ship</p>",
        id: "release",
        placement: "chat",
        script: null,
        session: SESSION,
        set_by: SESSION,
        set_ts: 1,
        created_ts: 1,
        template: null,
        title: "Ship the release?",
      }),
      "GET /api/sessions": () => [],
    });
    const log = await renderTranscript([lensEntry("l1", AT), lensEntry("l2", AT + 1_000)]);
    const lenses = await within(log).findAllByRole("article", { name: "Lens: Ship the release?" });
    expect(lenses).toHaveLength(2);
    expect(within(lenses[0] as HTMLElement).getByText("Replaced")).toBeTruthy();
    expect(within(lenses[1] as HTMLElement).queryByText("Replaced")).toBeNull();
    const frame = await waitFor(() => {
      const found = lenses[1]?.querySelector("iframe");
      expect(found).toBeTruthy();
      return found as HTMLIFrameElement;
    });
    expect(lensDocumentOf(frame)).toContain("<p>Ready to ship</p>");
    expect(lenses[0]?.querySelector("iframe")).toBeNull();
  });
});

describe("a chat lens set outside a tool call", () => {
  it("draws in the chat at its first set time though no lens_set call of the transcript anchors it", async () => {
    serve({
      [`GET /api/sessions/${SESSION}/status`]: () => STATUS,
      "GET /api/snapshot": () => snapshotFixture,
      "GET /api/egress": () => ({ hosts: [], secrets: [] }),
      "GET /api/lenses": () => ({
        lenses: [
          {
            actions: [],
            question: null,
            created_ts: (AT + 45_000) / 1000,
            html: "<p>From a shell</p>",
            id: "from-bash",
            placement: "chat",
            script: null,
            session: SESSION,
            set_by: SESSION,
            set_ts: (AT + 45_000) / 1000,
            template: null,
            title: "Set from bash",
          },
        ],
      }),
      "GET /api/lenses/:id": () => ({
        actions: [],
        question: null,
        created_ts: (AT + 45_000) / 1000,
        html: "<p>From a shell</p>",
        id: "from-bash",
        placement: "chat",
        script: null,
        session: SESSION,
        set_by: SESSION,
        set_ts: (AT + 45_000) / 1000,
        template: null,
        title: "Set from bash",
      }),
      "GET /api/sessions": () => [],
    });
    const log = await renderTranscript();
    const lens = await within(log).findByRole("article", { name: "Lens: Set from bash" });
    const reply = within(log).getByText("It is moving.");
    const next = within(log).getByText("And the review?");
    expect(reply.compareDocumentPosition(lens) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(lens.compareDocumentPosition(next) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    const frame = await waitFor(() => {
      const found = lens.querySelector("iframe");
      expect(found).toBeTruthy();
      return found as HTMLIFrameElement;
    });
    expect(lensDocumentOf(frame)).toContain("<p>From a shell</p>");
  });
});

describe("a session's IRC lines", () => {
  it("name both ends by session, and a recipient's pid by the session that holds it, never `me` or a number", async () => {
    const log = await renderTranscript([
      entry({ at: AT, from: "Lead", role: "irc", text: "TASK fix: the login loops" }),
      entry({
        at: AT + 1_000,
        call: { id: "w1", name: "write" },
        role: "tool",
        sent: { pid: 75372, text: "Done: the login redirect is fixed." },
        text: "write: agent://75372",
      }),
      entry({
        at: AT + 2_000,
        call: { id: "w1", name: "write" },
        role: "result",
        text: "delivered",
      }),
    ]);
    expect(
      await within(log).findByRole("button", { name: /^Message from Lead to SpongyTesla: TASK/u }),
    ).toBeDefined();
    await userEvent.setup().click(within(log).getByRole("button", { name: /Messaged Lead/u }));
    expect(
      await within(log).findByRole("button", {
        name: "Message from SpongyTesla to Lead: Done: the login redirect is fixed.",
      }),
    ).toBeDefined();
    expect(log.textContent).not.toMatch(/75372|\bme\b|write/u);
  });

  it("draw a message sent by name as the same line, its recipient the name it was sent to", async () => {
    const log = await renderTranscript([
      entry({
        at: AT,
        call: { id: "w1", name: "write" },
        role: "tool",
        sent_named: { name: "ReviewOverlord52", text: "Review #58, please." },
        text: "write: agent://ReviewOverlord52",
      }),
      entry({ at: AT + 1_000, call: { id: "w1", name: "write" }, role: "result", text: "ok" }),
    ]);
    await userEvent
      .setup()
      .click(within(log).getByRole("button", { name: /Messaged ReviewOverlord52/u }));
    expect(
      await within(log).findByRole("button", {
        name: "Message from SpongyTesla to ReviewOverlord52: Review #58, please.",
      }),
    ).toBeDefined();
    expect(log.textContent).not.toMatch(/write/u);
  });
});

describe("the groups of thinking and calls", () => {
  it("stay open as the user opened them, until flipping Details forgets their choice", async () => {
    const root = createRootRoute({ component: Details });
    const router = createRouter({
      history: createMemoryHistory({ initialEntries: ["/"] }),
      routeTree: root,
    });
    render(
      <QueryClientProvider client={new QueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    await screen.findByRole("log");
    const opened = () =>
      screen.getAllByRole("button", { name: /^Worked for/u }).map((b) => b.ariaExpanded);
    expect(opened()).toEqual(["false", "false"]);
    await userEvent.click(
      screen.getAllByRole("button", { name: /^Worked for/u })[0] as HTMLElement,
    );
    expect(opened()).toEqual(["true", "false"]);
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(opened()).toEqual(["true", "true"]);
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(opened()).toEqual(["false", "false"]);
  });
});

describe("the rows inside a group", () => {
  it("open with the Details switch, at every level, and fold again with it", async () => {
    const root = createRootRoute({ component: Details });
    const router = createRouter({
      history: createMemoryHistory({ initialEntries: ["/"] }),
      routeTree: root,
    });
    render(
      <QueryClientProvider client={new QueryClient()}>
        <RouterProvider router={router} />
      </QueryClientProvider>,
    );
    await screen.findByRole("log");
    expect(screen.queryByRole("button", { name: /^Thinking/u })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    const inner = screen.getAllByRole("button", { name: /^(Thinking|bash: )/u });
    expect(inner.map((b) => b.ariaExpanded)).toEqual(["true", "true", "true", "true"]);
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.queryByRole("button", { name: /^Thinking/u })).toBeNull();
  });
});

describe("the reply the view reads inside", () => {
  /** A log 400 px tall at the page's top, its turns at the given tops, each holding replies at `[top, bottom]`. */
  function layOut(turns: readonly { top: number; replies: readonly [number, number][] }[]) {
    const log = document.createElement("div");
    const rows = document.createElement("div");
    const rect = (top: number, bottom: number) => () =>
      ({ bottom, height: bottom - top, top }) as DOMRect;
    log.getBoundingClientRect = rect(0, 400);
    Object.defineProperty(log, "clientHeight", { value: 400 });
    for (const t of turns) {
      const turn = document.createElement("section");
      turn.getBoundingClientRect = rect(t.top, t.top + 1);
      for (const [top, bottom] of t.replies) {
        const reply = document.createElement("div");
        reply.setAttribute("data-reply", "");
        reply.getBoundingClientRect = rect(top, bottom);
        turn.append(reply);
      }
      rows.append(turn);
    }
    log.append(rows);
    return { log, rows };
  }

  it("is a reply taller than the view that crosses its top edge and reaches past its middle", () => {
    const { log, rows } = layOut([
      { replies: [[-900, -500]], top: -1000 },
      { replies: [[-300, 900]], top: -400 },
      { replies: [[50, 90]], top: 20 },
    ]);
    expect(replyAbove(log, rows)).toBe(rows.children[1]?.firstElementChild);
  });

  it("is none when the reply fits the view, ends above its middle, or the view is above every turn", () => {
    const fits = layOut([{ replies: [[-100, 300]], top: -200 }]);
    expect(replyAbove(fits.log, fits.rows)).toBeNull();
    const ends = layOut([{ replies: [[-900, 150]], top: -1000 }]);
    expect(replyAbove(ends.log, ends.rows)).toBeNull();
    const above = layOut([{ replies: [[-900, 900]], top: 100 }]);
    expect(replyAbove(above.log, above.rows)).toBeNull();
  });

  it("counts a reply ending within the buttons' room of the middle, so they do not flicker", () => {
    const { log, rows } = layOut([{ replies: [[-900, 190]], top: -1000 }]);
    expect(replyAbove(log, rows)).toBeNull();
    expect(replyAbove(log, rows, 40)).toBe(rows.firstElementChild?.firstElementChild);
  });
});
