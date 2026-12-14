import type { TranscriptEntry } from "@overlord/api/events";
import { initial } from "@overlord/core/chat/fold";
import { HELD_WHOLE } from "@overlord/core/chat/useSessionEvents";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect, useState } from "react";
import { expect, fn, userEvent, waitFor } from "storybook/test";
import { NOW } from "../../../.storybook/app";
import { Transcript } from "./Transcript";

const START = NOW - 10 * 60_000;

function entry(over: Partial<TranscriptEntry> & Pick<TranscriptEntry, "at" | "role" | "text">) {
  return { id: `${over.role}-${over.at}`, key: `${over.role}:${over.at}`, ts: null, ...over };
}

/** The user's question, the main session's turn of thinking, calls and a reply; then a turn that is a reply alone. */
const ENTRIES: TranscriptEntry[] = [
  entry({
    at: START,
    role: "user",
    text: "Is the merge queue moving? Rebase #741 if it is stuck.",
  }),
  entry({ at: START + 2_000, role: "thinking", text: "The queue's head is #741: read its row." }),
  entry({
    at: START + 4_000,
    call: { id: "c1", name: "bash" },
    role: "tool",
    text: "bash: overlord merge status --project /perso/overlord",
  }),
  entry({
    at: START + 9_000,
    call: { id: "c1", name: "bash" },
    role: "result",
    text: "#741 gate green, waiting on its reviewer",
  }),
  entry({
    at: START + 74_000,
    role: "assistant",
    text: [
      "The queue is moving. **#741** has a green gate and waits on its reviewer, who picked it up four minutes ago; nothing to rebase.",
      "",
      "Behind it, **#742** and **#745** are queued on their heads. Once #741 merges the queue rebases both, and the next merge should land within the hour.",
    ].join("\n"),
  }),
  entry({ at: START + 300_000, role: "user", text: "And the review on #742?" }),
  entry({
    at: START + 310_000,
    role: "assistant",
    text: "Approved at `b62e750`; it merges once #741 lands.",
  }),
];

/** A reply taller than the view: the reader inside it has its start out of view. */
const LONG = Array.from(
  { length: 24 },
  (_, i) =>
    `Step ${i + 1}: the table of contents lists every section of the home page, each linked to its anchor, so the reader jumps to it.`,
).join("\n\n");

/** The user's question, the main session's long reply, then the run's failed call: what the pill used to cover. */
const RUNNING: TranscriptEntry[] = [
  entry({ at: NOW, role: "user", text: "Write the home's TOC." }),
  entry({ at: NOW + 1_000, role: "assistant", text: LONG }),
  entry({
    at: NOW + 2_000,
    call: { id: "c1", name: "bash" },
    role: "tool",
    text: "bash: cd ~/workspace/ol-home && cat > /tmp/toc.md <<'EOF'",
  }),
  entry({
    at: NOW + 3_000,
    call: { id: "c1", name: "bash" },
    error: true,
    role: "result",
    text: "exit 1",
  }),
];

const meta = {
  args: {
    act: fn(),
    session: "SpongyTesla",
    asks: [],
    details: false,
    dismiss: fn(),
    empty: "Write below to start the conversation.",
    history: HELD_WHOLE,
    loadEarlier: fn(),
    loading: false,
    project: "/test/workspace",
    resend: fn(),
    sends: 0,
    sent: [],
    state: initial(ENTRIES),
  },
  component: Transcript,
  decorators: [
    (Story) => (
      <div className="reading flex h-dvh min-w-0 flex-col bg-(--reading)">
        <Story />
      </div>
    ),
  ],
  parameters: { layout: "fullscreen" },
  title: "Features/Chat/Transcript",
} satisfies Meta<typeof Transcript>;

export default meta;
type Story = StoryObj<typeof meta>;

/** The transcript is still being read: a wait in place of a "No messages yet" the conversation may not deserve. */
export const Loading: Story = { args: { loading: true, state: initial([]) } };

/** Each session turn starts at the column's edge, its start time at the end of its first line. */
export const Turns: Story = {};

/** A long session's latest page: the way to the page above at the top of the log. */
export const EarlierAbove: Story = {
  args: { history: { ...HELD_WHOLE, above: 9_400, lines: 10_000, more: true } },
  play: async ({ args, canvas }) => {
    await userEvent.click(await canvas.findByRole("button", { name: "Load earlier messages" }));
    await expect(args.loadEarlier).toHaveBeenCalledOnce();
  },
};

/** The session file was rewritten under the cursor: the log says it was read again from its latest messages. */
export const ReadAgain: Story = {
  args: {
    history: {
      ...HELD_WHOLE,
      above: 9_400,
      dropped: "entry e9 is no longer before byte 51",
      lines: 10_000,
      more: true,
    },
  },
};

/** Overlordd's notice over IRC after the user's exchange: a message from overlord, beside their own but never drawn as their. */
export const NoticeFromOverlord: Story = {
  args: {
    state: initial([
      ...ENTRIES,
      entry({
        at: START + 420_000,
        from: "overlord",
        role: "irc",
        text: "[merge] acme/overlord#741 merged\nfrom overlord\n\nNext in the queue: #742.",
      }),
      entry({
        at: START + 425_000,
        role: "assistant",
        text: "#741 merged; #742 is next in the queue and its review is approved.",
      }),
    ]),
  },
  play: async ({ canvas }) => {
    await expect(
      canvas.getByRole("button", { name: /^Message from overlord to me: /u }),
    ).toBeVisible();
  },
};

/** The user scrolls `log` to `top` with the wheel: only the user's own input takes the log off its end. */
function scrollAsUser(log: HTMLElement, top: number) {
  log.dispatchEvent(new WheelEvent("wheel", { bubbles: true, deltaY: top - log.scrollTop }));
  log.scrollTop = top;
}

/** A view shorter than the long reply, whatever the viewport. */
const SHORT_VIEW: Story["decorators"] = [
  (Story) => (
    <div className="flex h-[32rem] min-h-0 flex-col">
      <Story />
    </div>
  ),
];

/** A long thread whose last reply keeps growing, a row every few ticks: what the view follows, or stops following once scrolled up. */
function StreamingThread(args: React.ComponentProps<typeof Transcript>) {
  const [rows, setRows] = useState(8);
  useEffect(() => {
    const tick = setInterval(() => setRows((n) => n + 1), 400);
    return () => clearInterval(tick);
  }, []);
  const entries = Array.from({ length: rows }, (_, i) =>
    entry({
      at: START + i * 1_000,
      role: i % 2 === 0 ? "user" : "assistant",
      text: i % 2 === 0 ? `Question ${i}` : `${LONG}\n\nReply ${i}`,
    }),
  );
  return <Transcript {...args} state={{ ...initial(entries), busy: true, startedAt: NOW }} />;
}

/** The thread follows its end while rows arrive; scrolled up, it stays put and shows "Latest", which follows again. */
export const Streaming: Story = {
  decorators: SHORT_VIEW,
  play: async ({ canvas, canvasElement }) => {
    const log = canvasElement.querySelector<HTMLElement>('[role="log"]');
    if (log === null) {
      throw new Error("no log");
    }
    const atEnd = () => log.scrollHeight - log.scrollTop - log.clientHeight <= 1;
    await waitFor(() => expect(atEnd()).toBe(true));
    const before = log.scrollHeight;
    await waitFor(() => expect(log.scrollHeight).toBeGreaterThan(before));
    await waitFor(() => expect(atEnd()).toBe(true));
    scrollAsUser(log, 0);
    const latest = await canvas.findByRole("button", { name: "Latest" });
    const grown = log.scrollHeight;
    await waitFor(() => expect(log.scrollHeight).toBeGreaterThan(grown));
    await expect(log.scrollTop).toBe(0);
    await userEvent.click(latest);
    await waitFor(() => expect(atEnd()).toBe(true));
    await waitFor(() => expect(canvas.queryByRole("button", { name: "Latest" })).toBeNull());
  },
  render: (args) => <StreamingThread {...args} />,
};

/** Pages of the session above the latest one, each a question and its reply. */
const PAGES = 3;

function olderPage(page: number): TranscriptEntry[] {
  const at = START - (page + 1) * 600_000;
  return [
    entry({ at, role: "user", text: `Older question ${page}` }),
    entry({ at: at + 1_000, role: "assistant", text: `${LONG}\n\nOlder reply ${page}` }),
  ];
}

/**
 * A running turn whose tool card prints a line a tick while replies stream in, and whose pages above land by themselves
 * (as a rejoin reads back the depth the user had loaded), each prepended over the rows the view follows.
 */
function FollowThroughThread(args: React.ComponentProps<typeof Transcript>) {
  const [ticks, setTicks] = useState(0);
  const [pages, setPages] = useState(0);
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    const tick = setInterval(() => setTicks((n) => n + 1), 120);
    return () => clearInterval(tick);
  }, []);
  useEffect(() => {
    if (pages < PAGES && ticks > 0 && ticks % 12 === 0) {
      setPages((n) => Math.min(PAGES, n + 1));
    }
  }, [pages, ticks]);
  const loadEarlier = () => {
    if (loading || pages >= PAGES) {
      return;
    }
    setLoading(true);
    setTimeout(() => {
      setPages((n) => Math.min(PAGES, n + 1));
      setLoading(false);
    }, 200);
  };
  const above = Array.from({ length: pages }, (_, i) => olderPage(pages - 1 - i)).flat();
  const replies = Array.from({ length: Math.floor(ticks / 8) }, (_, i) =>
    entry({
      at: NOW + 10_000 + i * 1_000,
      role: "assistant",
      text: `Reply ${i}: ${LONG.slice(0, 240)}`,
    }),
  );
  const call = entry({
    at: NOW + 5_000,
    call: { id: "live", name: "bash" },
    role: "tool",
    text: "bash: bun test --watch",
  });
  const output = Array.from({ length: Math.min(ticks, 60) }, (_, i) => `test ${i + 1} passed`).join(
    "\n",
  );
  const state = {
    ...initial([...above, ...RUNNING.slice(0, 2), call, ...replies]),
    busy: true,
    startedAt: NOW,
    tools: new Map([
      [
        "live",
        {
          args: { command: "bun test --watch" },
          background: false,
          done: false,
          images: [],
          isError: false,
          name: "bash",
          result: output,
        },
      ],
    ]),
  };
  return (
    <Transcript
      {...args}
      details={true}
      history={{
        ...HELD_WHOLE,
        above: (PAGES - pages) * 100,
        lines: (PAGES + 1) * 100,
        loading,
        more: pages < PAGES,
      }}
      loadEarlier={loadEarlier}
      state={state}
    />
  );
}

/**
 * While the turn runs, its tool card grows, replies stream in and pages of history land above: the view keeps following
 * its end through all of it, never showing "Latest", until the user scrolls up.
 */
export const FollowsThroughHistoryAndGrowth: Story = {
  decorators: SHORT_VIEW,
  play: async ({ canvas, canvasElement }) => {
    const log = canvasElement.querySelector<HTMLElement>('[role="log"]');
    if (log === null) {
      throw new Error("no log");
    }
    const atEnd = () => log.scrollHeight - log.scrollTop - log.clientHeight <= 1;
    let lost = 0;
    const watch = () => {
      if (canvas.queryByRole("button", { name: "Latest" }) !== null) {
        lost += 1;
      }
      frame = requestAnimationFrame(watch);
    };
    let frame = requestAnimationFrame(watch);
    await canvas.findByText("Older question 0", {}, { timeout: 8_000 });
    await canvas.findByText(/^Reply 6:/u, {}, { timeout: 8_000 });
    cancelAnimationFrame(frame);
    await expect(lost).toBe(0);
    await waitFor(() => expect(atEnd()).toBe(true));
    scrollAsUser(log, log.scrollTop - 400);
    const latest = await canvas.findByRole("button", { name: "Latest" });
    await userEvent.click(latest);
    await waitFor(() => expect(atEnd()).toBe(true));
  },
  render: (args) => <FollowThroughThread {...args} />,
};

/**
 * A turn running, the view following its end inside a long reply: the way back to the reply's start shows, and the log
 * keeps room for it, so the last line stays above the pill.
 */
export const InsideLongReply: Story = {
  args: { state: { ...initial(RUNNING), busy: true, startedAt: NOW } },
  decorators: SHORT_VIEW,
  play: async ({ canvas, canvasElement }) => {
    const pill = await canvas.findByRole("button", { name: "Start of reply" });
    const log = canvasElement.querySelector<HTMLElement>('[role="log"]');
    await expect(log).not.toBeNull();
    if (log === null) {
      return;
    }
    // Still following the end: the bottom of the log in view, every row above the pill.
    await waitFor(() =>
      expect(log.scrollHeight - log.scrollTop - log.clientHeight).toBeLessThanOrEqual(1),
    );
    // The last row, not the rows' box: that one runs on under the pill, by its padding.
    const rows = log.querySelectorAll(":scope > * > *");
    const lastRow = rows.item(rows.length - 1);
    if (lastRow == null) {
      throw new Error("no rows");
    }
    const last = lastRow.getBoundingClientRect().bottom;
    await expect(last).toBeLessThanOrEqual(pill.getBoundingClientRect().top);
  },
};

/**
 * Reading above the end of a reply, the floating buttons come in without moving the view: the scroll position holds
 * through their entrance and focus stays where it was.
 */
export const ButtonsLeaveTheScrollBe: Story = {
  args: { state: initial(RUNNING) },
  decorators: SHORT_VIEW,
  play: async ({ canvas, canvasElement }) => {
    const log = canvasElement.querySelector<HTMLElement>('[role="log"]');
    if (log === null) {
      throw new Error("no log");
    }
    await canvas.findByText(/^Step 2:/u);
    await waitFor(() =>
      expect(log.scrollHeight - log.scrollTop - log.clientHeight).toBeLessThanOrEqual(1),
    );
    let height = -1;
    await waitFor(
      async () => {
        const settled = log.scrollHeight === height;
        height = log.scrollHeight;
        await new Promise((resolve) => setTimeout(resolve, 150));
        expect(settled).toBe(true);
      },
      { timeout: 5000 },
    );
    // Mid-reply: past its start, far from the end, so both buttons come in.
    scrollAsUser(log, (log.scrollHeight - log.clientHeight) / 2);
    await new Promise((resolve) => setTimeout(resolve, 100));
    const before = log.scrollTop;
    const focused = document.activeElement;
    const jump = await canvas.findByRole("button", { name: "Latest" });
    await canvas.findByRole("button", { name: "Start of reply" });
    // Through the whole entrance and a moment after it.
    for (let frame = 0; frame < 12; frame += 1) {
      await expect(log.scrollTop).toBe(before);
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    await waitFor(() =>
      expect(Number(getComputedStyle(jump.parentElement as Element).opacity)).toBe(1),
    );
    await expect(log.scrollTop).toBe(before);
    await expect(document.activeElement).toBe(focused);
  },
};

/** A reply that fits the view: nothing to go back to, so no pill. */
export const ShortReply: Story = {
  args: {
    state: initial([
      RUNNING[0] as TranscriptEntry,
      { ...(RUNNING[1] as TranscriptEntry), text: "Done: the TOC is in." },
    ]),
  },
  decorators: SHORT_VIEW,
  play: async ({ canvas }) => {
    await canvas.findByText("Done: the TOC is in.");
    await expect(canvas.queryByRole("button", { name: "Start of reply" })).toBeNull();
  },
};

/**
 * The user reading at the end of a long reply wheels up a little, less than a screen: the view stays where they put it when
 * the log's room changes, never pulled back to the end.
 */
export const ScrollUpNearTheEnd: Story = {
  args: { state: initial(RUNNING.slice(0, 2)) },
  decorators: SHORT_VIEW,
  play: async ({ canvas, canvasElement }) => {
    await canvas.findByRole("button", { name: "Start of reply" });
    const log = canvasElement.querySelector<HTMLElement>('[role="log"]');
    const panel = log?.parentElement?.parentElement;
    if (log == null || panel == null) {
      throw new Error("no log");
    }
    const settle = () => new Promise((done) => setTimeout(done, 300));
    await waitFor(() =>
      expect(log.scrollHeight - log.scrollTop - log.clientHeight).toBeLessThanOrEqual(1),
    );
    await settle();
    // The user scrolls up 40 px, well within a screen.
    scrollAsUser(log, log.scrollTop - 40);
    await settle();
    const reading = log.scrollTop;
    // The panel loses a few lines of room: a view that has been left reads on from the same place.
    panel.style.height = "30rem";
    await settle();
    await expect(Math.abs(log.scrollTop - reading)).toBeLessThanOrEqual(1);
  },
};

/** The chat's header over a view shorter than the long reply: what a cited excerpt's comment field never draws over. */
const UNDER_HEADER: Story["decorators"] = [
  (Story) => (
    <div className="flex h-[32rem] min-h-0 flex-col">
      <header className="flex h-12 shrink-0 items-center border-b bg-card px-4 text-sm">
        Chat
      </header>
      <Story />
    </div>
  ),
];

/**
 * A comment field open on an excerpt, then the excerpt scrolled up past the view's top: the field goes with it, never
 * over the header, and comes back with its draft when the excerpt does.
 */
export const CommentScrolledAway: Story = {
  args: { state: initial(RUNNING) },
  decorators: UNDER_HEADER,
  play: async ({ canvas, canvasElement }) => {
    const log = canvasElement.querySelector<HTMLElement>('[role="log"]');
    const header = canvasElement.querySelector("header");
    if (log === null || header === null) {
      throw new Error("no log or header");
    }
    const step = await canvas.findByText(/^Step 2:/u);
    await waitFor(() =>
      expect(log.scrollHeight - log.scrollTop - log.clientHeight).toBeLessThanOrEqual(1),
    );
    // The reply renders in pieces and the scroller follows its growth: scroll away only once it holds still.
    let height = -1;
    await waitFor(
      async () => {
        const settled = log.scrollHeight === height;
        height = log.scrollHeight;
        await new Promise((resolve) => setTimeout(resolve, 150));
        expect(settled).toBe(true);
      },
      { timeout: 5000 },
    );
    scrollAsUser(log, 0);
    await new Promise((resolve) => setTimeout(resolve, 300));
    await expect(log.scrollTop).toBe(0);
    await expect(step.getBoundingClientRect().bottom).toBeLessThan(
      log.getBoundingClientRect().bottom,
    );
    const text = step.firstChild;
    if (!(text instanceof Text)) {
      throw new Error("no text in step 2");
    }
    const range = document.createRange();
    range.setStart(text, 0);
    range.setEnd(text, 6);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    await userEvent.click(await canvas.findByRole("button", { name: "Cite" }));
    const field = await canvas.findByRole("textbox", { name: "Comment on the cited excerpt" });
    await userEvent.type(field, "keep me");
    // Far enough that a field following its excerpt would sit across the header's middle.
    const head = header.getBoundingClientRect();
    const at = field.getBoundingClientRect();
    const away = at.top - head.top - 4;
    const before = log.scrollTop;
    log.scrollTop = before + away;
    await waitFor(() => expect(field).not.toBeVisible());
    await expect(
      header.contains(document.elementFromPoint(at.left + 10, head.top + head.height / 2)),
    ).toBe(true);
    log.scrollTop = before;
    await waitFor(() => expect(field).toBeVisible());
    await expect(field).toHaveValue("keep me");
  },
};

/** Every kind of meta row a transcript draws, stacked as in a real conversation, short and long. */
const META: TranscriptEntry[] = [
  entry({
    at: START,
    from: "FlimsyCarson",
    role: "irc",
    text: "QUESTION: [privileged-access] the vault tool needs a second reviewer before it can read the deploy keys; should I ask RubberyElion to assign one, or wait for the user's call on D4?",
  }),
  entry({
    at: START + 2_000,
    role: "thinking",
    text: "FlimsyCarson needs a reviewer: ask the main session.",
  }),
  entry({
    at: START + 4_000,
    call: { id: "m1", name: "bash" },
    role: "tool",
    text: "bash: overlord reviewer show --project /perso/overlord",
  }),
  entry({
    at: START + 9_000,
    call: { id: "m1", name: "bash" },
    role: "result",
    text: "slot 1 idle, slot 2 reviewing #921",
  }),
  entry({
    at: START + 68_000,
    role: "assistant",
    text: "Slot 1 is idle: I asked RubberyElion to give FlimsyCarson's review to it.",
  }),
  entry({
    at: START + 120_000,
    from: "overlord",
    role: "irc",
    text: "[merge] Les-Sherpas/overlord#921 merged\nfrom overlord\n\nNext in the queue: #924.",
  }),
  entry({ at: START + 122_000, role: "thinking", text: "Rebase onto main, then rerun the gate." }),
  ...[
    "git fetch origin",
    "git rebase origin/main",
    "bun run lint",
    "bun run typecheck",
    "just test",
  ].flatMap((command, i) => [
    entry({
      at: START + 124_000 + i * 1_000,
      call: { id: `g${i}`, name: "bash" },
      role: "tool",
      text: `bash: ${command}`,
    }),
    entry({
      at: START + 130_000 + i * 8_000,
      call: { id: `g${i}`, name: "bash" },
      error: i === 4,
      role: "result",
      text: i === 4 ? "1 failed: chat/Group.test.tsx" : "ok",
    }),
  ]),
  entry({
    at: START + 176_000,
    role: "assistant",
    text: "The gate failed on one test; fixing it.",
  }),
  entry({
    at: START + 180_000,
    role: "notice",
    text: "Compacted the session: 182k tokens summarised into 9k.",
  }),
  entry({ at: START + 240_000, role: "user", text: "Stop there, I'll take it from here." }),
  entry({ at: START + 242_000, role: "notice", text: "Interrupted by user" }),
];

/** The one-line rows that tell what happened behind the scenes: work, IRC both ways, notices, a failure, a stop. */
export const EveryMetaRow: Story = {
  args: { state: { ...initial(META), busy: true, startedAt: Date.now() - 8_000 } },
};
