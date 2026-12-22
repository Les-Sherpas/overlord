import {
  type AgentDelta,
  type AgentEvent,
  type AgentMessage,
  parseFrame,
  type SessionEventFrame,
  type TranscriptEntry,
} from "@overlord/api/events";
import { describe, expect, it } from "vitest";
import { liveEntry } from "./compaction";
import {
  type ChatState,
  drawnRows,
  fold,
  groupLabel,
  groupRows,
  groupTitle,
  initial,
  liveEntries,
  messageEntries,
  needsCompactionStandIn,
  resync,
  type ShownRow,
  type Spoken,
  span,
  type ToolGroup,
  turnsOf,
  WORKING_KEY,
} from "./fold";

const AT = 1_700_000_000_000;
const KEY = `assistant:${AT}`;

function entry(over: Partial<TranscriptEntry> = {}): TranscriptEntry {
  return {
    at: AT,
    id: "e1",
    key: KEY,
    role: "assistant",
    text: "re: hi done",
    ts: "2026-11-25T10:00:00.000Z",
    ...over,
  };
}

function agentFrame(seq: number, data: AgentEvent): SessionEventFrame {
  return { data, event: "agent", id: `42.${seq}` };
}

function entryFrame(id: string, data: TranscriptEntry): SessionEventFrame {
  return { data, event: "entry", id };
}

const message = { content: [], role: "assistant", timestamp: AT };

/** One assistant message streamed as the agent writes it with `messageUpdates: "delta"`. */
function streamed(): SessionEventFrame[] {
  return [
    agentFrame(1, { message, messageId: "msg-1", type: "message_start" }),
    agentFrame(2, {
      assistantMessageEvent: {
        block: { text: "", type: "text" },
        contentIndex: 0,
        type: "text_start",
      },
      message: { role: "assistant" },
      messageId: "msg-1",
      type: "message_update",
    }),
    agentFrame(3, {
      assistantMessageEvent: { contentIndex: 0, delta: "re: hi", type: "text_delta" },
      message: { role: "assistant" },
      messageId: "msg-1",
      type: "message_update",
    }),
    agentFrame(4, {
      assistantMessageEvent: { contentIndex: 0, delta: " done", type: "text_delta" },
      message: { role: "assistant" },
      messageId: "msg-1",
      type: "message_update",
    }),
    agentFrame(5, {
      message: { ...message, content: [{ text: "re: hi done", type: "text" }] },
      messageId: "msg-1",
      type: "message_end",
    }),
  ];
}

function nth(frames: readonly SessionEventFrame[], i: number): SessionEventFrame {
  const frame = frames[i];
  if (frame === undefined) {
    throw new Error(`no frame ${i}`);
  }
  return frame;
}

function shown(state: ChatState): string[] {
  return [...state.entries, ...liveEntries(state).map((l) => l.entry)].map(
    (e) => `${e.role}:${e.text}`,
  );
}

describe("fold", () => {
  it("shows a message once: history, then its agent frames, then its entry", () => {
    let state = initial([entry()]);
    for (const frame of streamed()) {
      state = fold(state, frame, AT);
    }
    state = fold(state, entryFrame("100:1:e1", entry()), AT);
    expect(shown(state)).toEqual(["assistant:re: hi done"]);
  });

  it("streams a message live, then swaps it for its entry", () => {
    let state = initial([]);
    const frames = streamed();
    for (const frame of frames.slice(0, 4)) {
      state = fold(state, frame, AT);
    }
    expect(shown(state)).toEqual(["assistant:re: hi done"]);
    expect(state.live).toHaveLength(1);
    state = fold(state, nth(frames, 4), AT);
    state = fold(state, entryFrame("100:1:e1", entry()), AT);
    expect(state.live).toHaveLength(0);
    expect(shown(state)).toEqual(["assistant:re: hi done"]);
  });

  it("draws a live user message's pictures, with or without words, then its entry's", () => {
    const image = { data: "aW5saW5l", mimeType: "image/png" };
    const sent = {
      content: [
        { text: "look", type: "text" },
        { ...image, type: "image" },
      ],
      role: "user",
      timestamp: AT,
    };
    const bare = { content: [{ ...image, type: "image" }], role: "user", timestamp: AT + 1 };
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: sent, messageId: "msg-1", type: "message_start" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(2, { message: bare, messageId: "msg-2", type: "message_start" }),
      AT,
    );
    const drawn = () =>
      drawnRows(state).map((row) =>
        row.kind === "message" ? [row.key, row.entry.text, row.entry.images] : [row.key],
      );
    const live = drawn();
    expect(live.map(([, text, images]) => [text, images])).toEqual([
      ["look", [image]],
      ["", [image]],
    ]);
    const persisted = entry({ images: [image], key: `user:${AT}`, role: "user", text: "look" });
    state = fold(state, entryFrame("100:1:e1", persisted), AT);
    expect(state.live).toHaveLength(1);
    expect(drawn()).toEqual(live);
  });

  it("draws a skill invocation as the user's own words with its skill, live then as its entry, never the skill's text", () => {
    const invoked = {
      attribution: "user",
      content:
        '[IMPORTANT: User invoked the "do" skill; follow its instructions.]\n\nUser: I merged the PR',
      customType: "skill-prompt",
      details: { args: "I merged the PR", name: "do", prompt: "/skill:do I merged the PR" },
      display: true,
      role: "custom",
      timestamp: AT,
    };
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: invoked, messageId: "msg-1", type: "message_start" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(2, { message: invoked, messageId: "msg-1", type: "message_end" }),
      AT,
    );
    const drawn = () =>
      drawnRows(state).map((row) =>
        row.kind === "message" ? [row.entry.role, row.entry.text, row.entry.skill] : [row.kind],
      );
    expect(drawn()).toEqual([["user", "/skill:do I merged the PR", "do"]]);
    const persisted = entry({
      key: `custom:${AT}`,
      role: "user",
      skill: "do",
      text: "/skill:do I merged the PR",
    });
    state = fold(state, entryFrame("100:1:e1", persisted), AT);
    expect(state.live).toHaveLength(0);
    expect(drawn()).toEqual([["user", "/skill:do I merged the PR", "do"]]);
  });

  it("draws an IRC message as its words from its sender, live then as its entry, never as the user's", () => {
    const told = {
      attribution: "agent",
      content:
        "<irc>\nIncoming IRC message from agent `87701`:\n\n[merge] s\nfrom overlord\n</irc>",
      customType: "irc:incoming",
      details: {
        from: "87701",
        fromLabel: "overlord",
        id: "x",
        message: "[merge] s\nfrom overlord\n",
      },
      display: true,
      role: "custom",
      timestamp: AT,
    };
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: told, messageId: "msg-1", type: "message_end" }),
      AT,
    );
    const drawn = () =>
      drawnRows(state).map((row) =>
        row.kind === "message" ? [row.entry.role, row.entry.text, row.entry.from] : [row.kind],
      );
    expect(drawn()).toEqual([["irc", "[merge] s\nfrom overlord", "overlord"]]);
    const persisted = entry({
      from: "overlord",
      key: `custom:${AT}`,
      role: "irc",
      text: "[merge] s\nfrom overlord",
    });
    state = fold(state, entryFrame("100:1:e1", persisted), AT);
    expect(state.live).toHaveLength(0);
    expect(drawn()).toEqual([["irc", "[merge] s\nfrom overlord", "overlord"]]);
  });

  it("keys a live message's rows as its persisted entries, so the end of a turn remounts none", () => {
    const call = { arguments: { command: "ls" }, id: "call-1", name: "bash", type: "toolCall" };
    const said = { ...message, content: [{ text: "looking", type: "text" }, call] };
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: said, messageId: "msg-1", type: "message_start" }),
      AT,
    );
    const live = drawnRows(state).map((row) => row.key);
    expect(live).toHaveLength(2);
    // The first of the message's two entries: its rows stay, one now drawn persisted.
    state = fold(state, entryFrame("100:1:e1", entry({ text: "looking" })), AT);
    expect(drawnRows(state).map((row) => row.key)).toEqual(live);
    state = fold(
      state,
      entryFrame(
        "100:1:e1",
        entry({ call: { id: "call-1", name: "bash" }, role: "tool", text: "bash: ls" }),
      ),
      AT,
    );
    expect(state.live).toHaveLength(0);
    expect(drawnRows(state).map((row) => row.key)).toEqual(live);
  });

  it("drops at turn end a live message the server wrote fewer entries for", () => {
    const call = { arguments: { command: "ls" }, id: "call-1", name: "bash", type: "toolCall" };
    const said = { ...message, content: [{ text: "looking", type: "text" }, call] };
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: said, messageId: "msg-1", type: "message_start" }),
      AT,
    );
    state = fold(state, entryFrame("100:1:e1", entry({ text: "looking" })), AT);
    state = fold(state, agentFrame(2, { messages: [], type: "agent_end" }), AT);
    expect(state.live).toHaveLength(0);
    expect(drawnRows(state).map((row) => row.kind)).toEqual(["message"]);
  });

  it("keeps every entry of one message, which share its key", () => {
    let state = initial([]);
    state = fold(state, entryFrame("100:1:e1", entry({ role: "thinking", text: "hmm" })), AT);
    state = fold(state, entryFrame("100:1:e1", entry()), AT);
    state = fold(state, entryFrame("100:1:e1", entry({ text: "resent" })), AT);
    state = fold(state, entryFrame("200:2:e2", entry({ text: "again" })), AT);
    expect(shown(state)).toEqual(["thinking:hmm", "assistant:re: hi done", "assistant:resent"]);
  });

  it("drops the updates of a resumed stream whose message start it never saw", () => {
    let state = initial([]);
    state = fold(state, nth(streamed(), 2), AT);
    expect(state.live).toHaveLength(0);
    expect(shown(state)).toEqual([]);
  });

  it("keeps the conversation on reset, until the transcript read again replaces it", () => {
    let state = initial([entry()]);
    state = fold(state, nth(streamed(), 0), AT);
    const before = state;
    state = fold(
      state,
      {
        data: { reason: "the agent's session changed", type: "reset" },
        event: "overlord",
      },
      AT,
    );
    expect(state.entries).toEqual(before.entries);
    expect(state.live).toEqual(before.live);
    expect(state.reset).toBe("the agent's session changed");
  });

  it("takes busy and the queue from hello, and follows agent_start and agent_end", () => {
    let state = initial([]);
    state = fold(
      state,
      {
        data: { busy: true, pid: 42, queue: { followUp: ["later"], steering: [] }, type: "hello" },
        event: "overlord",
      },
      AT,
    );
    expect(state.busy).toBe(true);
    expect(state.queue.followUp).toEqual(["later"]);
    state = fold(state, agentFrame(1, { isTerminal: true, messages: [], type: "agent_end" }), AT);
    expect(state.busy).toBe(false);
    state = fold(state, agentFrame(2, { type: "agent_start" }), AT);
    expect(state.busy).toBe(true);
  });

  it("holds omp's next-message offer from its frame until the next turn retires it", () => {
    let state = initial([]);
    expect(state.prediction).toBeUndefined();
    state = fold(
      state,
      agentFrame(1, { choices: ["run the tests", "show the diff"], type: "composer_prediction" }),
      AT,
    );
    expect(state.prediction).toEqual(["run the tests", "show the diff"]);
    state = fold(state, agentFrame(2, { type: "agent_start" }), AT);
    expect(state.prediction).toBeNull();
    state = fold(state, agentFrame(3, { choices: null, type: "composer_prediction" }), AT);
    expect(state.prediction).toBeNull();
  });

  it("updates a tool call by toolCallId", () => {
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, {
        args: { command: "true" },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_start",
      }),
      AT,
    );
    expect(state.tools.get("call-1")).toMatchObject({ done: false, name: "bash" });
    state = fold(
      state,
      agentFrame(2, {
        isError: true,
        result: { content: [{ text: "boom", type: "text" }] },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_end",
      }),
      AT,
    );
    expect(state.tools.get("call-1")).toMatchObject({ done: true, isError: true, result: "boom" });
  });

  it("keeps a backgrounded call done: the job's updates after it returned never reopen it", () => {
    // omp 19.4.4: `bash` returns `[backgrounded as …]` with `details.async.state: "running"`, then its job keeps
    // reporting through `tool_execution_update` (`onDetachedToolUpdate`) until one says `completed`.
    const job = (state: string) => ({ async: { jobId: "git-show", state, type: "bash" } });
    const update = (seq: number, state: string, text: string) =>
      agentFrame(seq, {
        args: { command: "git show" },
        partialResult: { content: [{ text, type: "text" }], details: job(state) },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_update",
      });
    let state = initial([]);
    for (const frame of [
      agentFrame(1, {
        args: { command: "git show" },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_start",
      }),
      agentFrame(2, {
        isError: false,
        result: {
          content: [{ text: "[backgrounded as git-show (incoming message)]", type: "text" }],
          details: job("running"),
        },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_end",
      }),
      update(3, "running", "commit e9a2eef3"),
    ]) {
      state = fold(state, frame, AT);
    }
    expect(state.tools.get("call-1")).toMatchObject({ background: true, done: true });
    state = fold(state, update(4, "completed", "commit e9a2eef3\n…"), AT);
    expect(state.tools.get("call-1")).toMatchObject({
      background: false,
      done: true,
      isError: false,
    });
    state = fold(state, update(5, "running", "late"), AT);
    expect(state.tools.get("call-1")).toMatchObject({ background: false, done: true });
  });

  it("a backgrounded job that fails marks its call failed", () => {
    let state = initial([]);
    for (const frame of [
      agentFrame(1, {
        args: {},
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_start",
      }),
      agentFrame(2, {
        result: { content: [], details: { async: { jobId: "j", state: "running" } } },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_end",
      }),
      agentFrame(3, {
        args: {},
        partialResult: { content: [], details: { async: { jobId: "j", state: "failed" } } },
        toolCallId: "call-1",
        toolName: "bash",
        type: "tool_execution_update",
      }),
    ]) {
      state = fold(state, frame, AT);
    }
    expect(state.tools.get("call-1")).toMatchObject({
      background: false,
      done: true,
      isError: true,
    });
  });

  it("draws a tool's pictures on its call: the live run's, then its persisted result's", () => {
    const call = entry({ call: { id: "call-1", name: "read" }, role: "tool", text: "read: a.png" });
    let state = initial([call]);
    state = fold(
      state,
      agentFrame(1, {
        isError: false,
        result: {
          content: [
            { data: "bGl2ZQ==", mimeType: "image/png", type: "image" },
            { data: `blob:sha256:${"0".repeat(64)}`, mimeType: "image/png", type: "image" },
            { text: "Read image file", type: "text" },
          ],
        },
        toolCallId: "call-1",
        toolName: "read",
        type: "tool_execution_end",
      }),
      AT,
    );
    const images = (s: ChatState) =>
      drawnRows(s).flatMap((row) => (row.kind === "call" ? [row.images] : []));
    // A blob ref names bytes the page cannot read: left for the persisted result.
    expect(images(state)).toEqual([[{ data: "bGl2ZQ==", mimeType: "image/png" }]]);
    state = fold(
      state,
      entryFrame(
        "f1",
        entry({
          call: { id: "call-1", name: "read" },
          id: "e2",
          images: [{ data: "c3RvcmVk", mimeType: "image/png" }],
          key: `toolResult:${AT}:call-1`,
          role: "result",
          text: "Read image file",
        }),
      ),
      AT,
    );
    expect(images(state)).toEqual([[{ data: "c3RvcmVk", mimeType: "image/png" }]]);
  });
});

function tool(key: string, id: string, name: string, at = AT): TranscriptEntry {
  return entry({ at, call: { id, name }, key, role: "tool", text: `${name}: x` });
}

function groups(shown: readonly ShownRow[]): ToolGroup[] {
  return shown.flatMap((row) => (row.kind === "group" ? [row] : []));
}

describe("groupRows", () => {
  it("folds each run of thinking and tool calls between messages into one group, keyed by its first row", () => {
    const rows = drawnRows(
      initial([
        entry({ key: "a:1", role: "thinking", text: "hmm" }),
        tool("a:1", "c1", "bash"),
        entry({ key: "u:2", role: "user", text: "go on" }),
        tool("a:3", "c2", "read"),
        entry({ key: "a:3", text: "done" }),
        entry({ key: "a:4", role: "thinking", text: "next" }),
      ]),
    );
    const shown = groupRows(rows, false);
    expect(shown.map((row) => row.kind)).toEqual(["group", "message", "group", "message", "group"]);
    expect(groups(shown).map((g) => [g.key, g.rows.length])).toEqual([
      [rows[0]?.key, 2],
      [rows[3]?.key, 1],
      [rows[5]?.key, 1],
    ]);
  });

  it("counts thoughts, calls per tool in first-seen order, and failed calls", () => {
    const shown = groupRows(
      drawnRows(
        initial([
          entry({ role: "thinking", text: "hmm" }),
          tool(KEY, "c1", "bash"),
          tool(KEY, "c2", "read"),
          tool(KEY, "c3", "bash"),
          entry({
            call: { id: "c2", name: "read" },
            error: true,
            key: "toolResult:2:c2",
            role: "result",
            text: "ENOENT",
          }),
        ]),
      ),
      false,
    );
    const [group] = groups(shown);
    expect(group).toMatchObject({
      calls: 3,
      failed: 1,
      thoughts: 1,
      tools: [
        { count: 2, name: "bash" },
        { count: 1, name: "read" },
      ],
    });
    expect(group === undefined ? null : groupLabel(group, (pid) => `agent ${pid}`)).toBe(
      "Thought · 3 tool calls (bash ×2, read)",
    );
  });

  it("names a message to another agent by its recipient, not as a `write` call", () => {
    const report = entry({
      call: { id: "c1", name: "write" },
      key: KEY,
      role: "tool",
      sent: { pid: 75372, text: "Done." },
      text: "write: agent://75372",
    });
    const [group] = groups(
      groupRows(
        drawnRows(
          initial([
            report,
            tool(KEY, "c2", "write"),
            { ...report, call: { id: "c3", name: "write" } },
            entry({ call: { id: "c3", name: "write" }, error: true, key: "k3", role: "result" }),
          ]),
        ),
        false,
      ),
    );
    expect(group).toMatchObject({
      messaged: [{ count: 1, to: { pid: 75372 } }],
      tools: [{ count: 2, name: "write" }],
    });
    expect(
      group === undefined
        ? null
        : groupLabel(group, (to) => ("pid" in to && to.pid === 75372 ? "Lead" : "?")),
    ).toBe("Messaged Lead · 2 tool calls (write ×2)");
  });

  it("names a message sent by name as that name, and counts one session messaged by pid and name once", () => {
    const sent = (id: string, to: { pid: number } | { name: string }) =>
      entry({
        call: { id, name: "write" },
        key: KEY,
        role: "tool",
        ...("pid" in to
          ? { sent: { pid: to.pid, text: "Done." } }
          : { sent_named: { name: to.name, text: "Done." } }),
        text: "write: agent://x",
      });
    const [group] = groups(
      groupRows(
        drawnRows(
          initial([
            sent("c1", { name: "Lead" }),
            sent("c2", { pid: 75372 }),
            sent("c3", { name: "ReviewOverlord52" }),
          ]),
        ),
        false,
      ),
    );
    expect(group).toMatchObject({
      messaged: [
        { count: 1, to: { name: "Lead" } },
        { count: 1, to: { pid: 75372 } },
        { count: 1, to: { name: "ReviewOverlord52" } },
      ],
      tools: [],
    });
    const peer = (to: { pid: number } | { name: string }) =>
      "pid" in to ? (to.pid === 75372 ? "Lead" : "?") : to.name;
    expect(group === undefined ? null : groupLabel(group, peer)).toBe(
      "Messaged Lead ×2, ReviewOverlord52",
    );
  });

  it("marks live only the tail group of a busy turn", () => {
    const rows = drawnRows(
      initial([
        tool("a:1", "c1", "bash"),
        entry({ key: "a:1", text: "so" }),
        tool("a:2", "c2", "bash"),
      ]),
    );
    expect(groups(groupRows(rows, true)).map((g) => g.live)).toEqual([false, true]);
    expect(groups(groupRows(rows, false)).map((g) => g.live)).toEqual([false, false]);
    const answered = drawnRows(
      initial([tool("a:1", "c1", "bash"), entry({ key: "a:2", text: "done" })]),
    );
    expect(groups(groupRows(answered, true)).map((g) => g.live)).toEqual([false]);
  });

  it("draws a running turn's Working line before any thinking or call, timed from its start", () => {
    const sent = drawnRows(initial([entry({ key: "user:1", role: "user", text: "go" })]));
    expect(groupRows(sent, false).at(-1)?.kind).toBe("message");
    const waiting = groupRows(sent, true, AT).at(-1);
    expect(waiting).toMatchObject({
      from: AT,
      key: WORKING_KEY,
      kind: "group",
      live: true,
      rows: [],
    });
    expect(waiting?.kind === "group" ? groupTitle(waiting, AT + 12_000) : null).toBe(
      "Working for 12s",
    );
    expect(groups(groupRows(drawnRows(initial([])), true)).map((g) => g.key)).toEqual([
      WORKING_KEY,
    ]);
    let state = fold(initial([]), agentFrame(1, { type: "agent_start" }), AT + 5_000);
    expect(state.startedAt).toBe(AT + 5_000);
    state = fold(state, agentFrame(2, { isTerminal: true, messages: [], type: "agent_end" }), AT);
    expect(state.startedAt).toBeNull();
    // The first thinking row takes the line's place; its time still runs from the turn's start.
    const thinking = drawnRows(
      initial([
        entry({ key: "user:1", role: "user", text: "go" }),
        entry({ at: AT + 3_000, key: "a:1", role: "thinking", text: "hmm" }),
      ]),
    );
    expect(groupRows(thinking, true, AT).at(-1)).toMatchObject({ from: AT, live: true });
    expect(groupRows(thinking, false, AT).at(-1)).toMatchObject({ from: AT + 3_000 });
  });

  it("keeps a group's key when its live rows turn persisted", () => {
    const call = { arguments: { command: "ls" }, id: "call-1", name: "bash", type: "toolCall" };
    const said = { ...message, content: [{ thinking: "hmm", type: "thinking" }, call] };
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: said, messageId: "msg-1", type: "message_start" }),
      AT,
    );
    const live = groupRows(drawnRows(state), true).map((row) => row.key);
    expect(live).toHaveLength(1);
    state = fold(state, entryFrame("100:1:e1", entry({ role: "thinking", text: "hmm" })), AT);
    state = fold(
      state,
      entryFrame(
        "100:1:e1",
        entry({ call: { id: "call-1", name: "bash" }, role: "tool", text: "bash: ls" }),
      ),
      AT,
    );
    expect(state.live).toHaveLength(0);
    expect(groupRows(drawnRows(state), true).map((row) => row.key)).toEqual(live);
  });

  it("labels a lone call and a lone thought", () => {
    const [call, thought] = groups(
      groupRows(
        drawnRows(
          initial([
            tool("a:1", "c1", "bash"),
            entry({ key: "a:2", text: "so" }),
            entry({ key: "a:3", role: "thinking", text: "hmm" }),
          ]),
        ),
        false,
      ),
    );
    expect([call, thought].map((g) => (g === undefined ? null : groupLabel(g)))).toEqual([
      "1 tool call (bash)",
      "Thought",
    ]);
  });

  it("spans a group from its first row to the reply that ends it, else to its latest row", () => {
    const [answered, last] = groups(
      groupRows(
        drawnRows(
          initial([
            entry({ at: AT, key: "a:1", role: "thinking", text: "hmm" }),
            entry({ at: AT + 134_000, key: "a:2", text: "so" }),
            entry({ at: AT + 200_000, key: "u:3", role: "user", text: "and?" }),
            tool("a:4", "c1", "bash", AT + 210_000),
            entry({
              at: AT + 255_000,
              call: { id: "c1", name: "bash" },
              key: "toolResult:5:c1",
              role: "result",
              text: "ok",
            }),
          ]),
        ),
        false,
      ),
    );
    expect([answered?.from, answered?.to]).toEqual([AT, AT + 134_000]);
    expect([last?.from, last?.to]).toEqual([AT + 210_000, AT + 255_000]);
  });

  it("titles a group by how long it worked: live, a span, or under a second or unknown", () => {
    const base = groups(
      groupRows(drawnRows(initial([entry({ key: "a:1", role: "thinking", text: "hmm" })])), false),
    )[0];
    if (base === undefined) {
      throw new Error("no group");
    }
    expect(groupTitle({ ...base, live: true })).toBe("Working");
    expect(groupTitle({ ...base, from: AT, to: AT + 134_000 })).toBe("Worked for 2m 14s");
    expect(groupTitle({ ...base, from: AT, to: AT + 400 })).toBe("Worked");
    expect(groupTitle({ ...base, from: null, to: null })).toBe("Worked");
    expect([45_000, 120_000, 3_780_000, 3_600_000].map(span)).toEqual(["45s", "2m", "1h 3m", "1h"]);
  });
});

describe("turnsOf", () => {
  it("draws each run of the session's groups and replies as one turn; a message to it or a notice stands alone", () => {
    const turns = turnsOf(
      groupRows(
        drawnRows(
          initial([
            entry({ key: "u:1", role: "user", text: "hi" }),
            entry({ key: "a:2", text: "on it" }),
            tool("a:3", "c1", "bash"),
            entry({ key: "a:4", text: "done" }),
            entry({ id: "n", key: null, role: "notice", text: "Interrupted by user" }),
            entry({ key: "a:5", role: "thinking", text: "again" }),
          ]),
        ),
        false,
      ),
    );
    expect(
      turns.map((t) =>
        t.kind === "one"
          ? t.row.entry.role
          : t.rows.map((r) => (r.kind === "group" ? "group" : r.entry.role)),
      ),
    ).toEqual(["user", ["assistant", "group", "assistant"], "notice", ["group"]]);
    const session = turns.filter((t) => t.kind === "session");
    expect(session.map((t) => t.key)).toEqual(session.map((t) => t.rows[0]?.key));
  });
});

/** A one-question form, as the main session asks a yes/no. */
const yesNo = (question: string) =>
  `<form><p>${question}</p><label><input type="radio" name="go" value="yes" checked> Yes</label><label><input type="radio" name="go" value="no"> No</label></form>`;

describe("asks", () => {
  const ask = (id: string, html: unknown) => ({
    arguments: { html },
    id,
    name: "ask",
    type: "toolCall" as const,
  });
  const asked = {
    content: [
      { text: "Two things.", type: "text" as const },
      { arguments: { command: "ls" }, id: "b1", name: "bash", type: "toolCall" as const },
      ask("k1", `  ${yesNo("Ship it now?")}  `),
      ask("k2", yesNo("Restart the lead?")),
      ask("k3", "<form><p>Ship it?</p></form>"),
      ask("k4", '<p>Ship it?</p><input name="go">'),
    ],
    role: "assistant",
    timestamp: AT,
  };
  const result = (toolCallId: string, toolName: string, isError: boolean) => ({
    content: [{ text: "r", type: "text" as const }],
    isError,
    role: "toolResult",
    timestamp: AT + 1,
    toolCallId,
    toolName,
  });

  it("maps a shown ask to its question after the words, a refused one to a tool line, as the server does", () => {
    expect(messageEntries(asked).map((e) => [e.role, e.text, e.call?.id ?? null])).toEqual([
      ["assistant", "Two things.", null],
      ["ask", yesNo("Ship it now?"), "k1"],
      ["ask", yesNo("Restart the lead?"), "k2"],
      ["tool", "bash: ls", "b1"],
      ["tool", "ask", "k3"],
      ["tool", "ask", "k4"],
    ]);
    expect(messageEntries(result("k1", "ask", false))).toEqual([]);
    expect(messageEntries(result("k3", "ask", true)).map((e) => e.role)).toEqual(["result"]);
    expect(messageEntries(result("b1", "bash", false)).map((e) => e.role)).toEqual(["result"]);
  });

  it("draws no ask in the session's turn: it waits in the head's Questions list", () => {
    const turns = turnsOf(
      groupRows(
        drawnRows(
          initial([
            entry({ key: "u:1", role: "user", text: "go" }),
            tool("a:2", "c1", "bash"),
            entry({
              call: { id: "k1", name: "ask" },
              key: "a:2",
              role: "ask",
              text: yesNo("Ship it?"),
            }),
            entry({
              call: { id: "k2", name: "ask" },
              key: "a:2",
              role: "ask",
              text: yesNo("Restart?"),
            }),
          ]),
        ),
        false,
      ),
    );
    expect(
      turns.map((t) =>
        t.kind === "one"
          ? t.row.entry.role
          : t.rows.map((r) => (r.kind === "group" ? "group" : r.entry.role)),
      ),
    ).toEqual(["user", ["group"]]);
  });

  it("draws a streamed ask under the key and in the count its persisted entries take, so the live message goes", () => {
    const live = fold(
      initial([]),
      agentFrame(1, { message: asked, messageId: "m1", type: "message_end" }),
      AT,
    );
    const liveKeys = drawnRows(live).map((r) => r.key);
    const persisted = messageEntries(asked).map((e, i) => ({ ...e, id: "e1", ts: `t${i}` }));
    let state = live;
    for (const e of persisted) {
      state = fold(state, entryFrame("c1", e), AT);
    }
    expect(state.live).toEqual([]);
    expect(drawnRows(state).map((r) => r.key)).toEqual(liveKeys);
  });

  it("keeps the steering mark of an answer delivered mid-turn, as the session file writes it", () => {
    // The session file's line for the user's answer steered into a running turn.
    const steered = {
      attribution: "user",
      content: [
        { text: "[ask k1] The user answered your ask:\n- Ship it?: Yes", type: "text" as const },
      ],
      role: "user",
      steering: true,
      timestamp: AT + 2,
    };
    expect(messageEntries(steered)).toEqual([
      expect.objectContaining({ role: "user", steering: true }),
    ]);
    const { steering: _, ...prompted } = steered;
    expect(messageEntries(prompted)[0]).not.toHaveProperty("steering");
  });
});

describe("chat lenses", () => {
  const call = (
    id: string,
    args: string | Record<string, unknown>,
    name = "mcp__overlord_lens_set",
  ) => ({
    arguments: args,
    id,
    name,
    type: "toolCall" as const,
  });
  const shown = {
    content: [
      call("l1", { id: "tasks-v2", placement: "chat", title: " Tasks v2 ", body: "<p>Ready</p>" }),
      call("l2", { id: "report", placement: "chat", title: "Report" }, "lens_set"),
      // A dashboard lens, a bad id, a bad title and a call still streaming stay tool lines.
      call("l3", { id: "board", placement: "dashboard", title: "Board" }),
      call("l4", { id: "Not Kebab", placement: "chat", title: "Bad" }),
      call("l5", { id: "empty", placement: "chat", title: "  " }),
      call("l6", '{"id":"tas'),
    ],
    role: "assistant",
    timestamp: AT,
  };

  it("maps a chat lens call to a lens entry in place of its tool line, any other call to a tool line", () => {
    expect(
      messageEntries(shown).map((e) => [e.role, e.text, e.call?.id ?? null, e.lens ?? null]),
    ).toEqual([
      ["lens", "Tasks v2", "l1", { id: "tasks-v2", title: "Tasks v2" }],
      ["lens", "Report", "l2", { id: "report", title: "Report" }],
      ["tool", "mcp__overlord_lens_set", "l3", null],
      ["tool", "mcp__overlord_lens_set", "l4", null],
      ["tool", "mcp__overlord_lens_set", "l5", null],
      ["tool", "mcp__overlord_lens_set", "l6", null],
    ]);
  });

  it("draws no result for a shown lens, and keeps a refused one's as a failed call", () => {
    const result = (isError: boolean) => ({
      content: [{ text: "r", type: "text" as const }],
      isError,
      role: "toolResult",
      timestamp: AT + 1,
      toolCallId: "l1",
      toolName: "mcp__overlord_lens_set",
    });
    expect(messageEntries(result(false))).toEqual([]);
    expect(messageEntries(result(true)).map((e) => e.role)).toEqual(["result"]);
  });
});

describe("a question call", () => {
  const call = (id: string, args: string | Record<string, unknown>, name: string) => ({
    arguments: args,
    id,
    name,
    type: "toolCall" as const,
  });

  it("stays a tool line, never a lens (a question lives in the Questions panel), and its result is not drawn", () => {
    const message = {
      content: [
        call(
          "q1",
          { id: "release-13-2", template: "go", title: " Release? " },
          "mcp__overlord_question",
        ),
        call(
          "q2",
          { id: "pick", placement: "chat", template: "choice", title: "Which?" },
          "question",
        ),
      ],
      role: "assistant",
      timestamp: AT,
    };
    expect(
      messageEntries(message).map((e) => [e.role, e.call?.id ?? null, e.lens ?? null]),
    ).toEqual([
      ["tool", "q1", null],
      ["tool", "q2", null],
    ]);
    const result = {
      content: [{ text: "r", type: "text" as const }],
      isError: false,
      role: "toolResult",
      timestamp: AT + 1,
      toolCallId: "q1",
      toolName: "mcp__overlord_question",
    };
    expect(messageEntries(result)).toEqual([]);
    expect(messageEntries({ ...result, isError: true }).map((e) => e.role)).toEqual(["result"]);
  });
});

describe("ticket cards", () => {
  const call = (id: string, name: string, args: string | Record<string, unknown>) => ({
    arguments: args,
    id,
    name,
    type: "toolCall" as const,
  });
  const reported = {
    content: [
      { text: "Two merged.", type: "text" as const },
      call("c1", "ticket_card", { kind: "ready", slugs: ["process-footprint"] }),
      call("c2", "ask", { html: yesNo("Upgrade now?") }),
      call("c3", "ticket_card", { kind: "upgrade", slugs: ["install-cats", "backup-host-key"] }),
      call("c4", "ticket_card", { kind: "merged", slugs: ["a", "b"] }),
      // Still streaming: its arguments are JSON text cut short.
      call("c5", "ticket_card", '{"kind":"live","slu'),
    ],
    role: "assistant",
    timestamp: AT,
  };
  const result = (toolCallId: string, isError: boolean) => ({
    content: [{ text: "r", type: "text" as const }],
    isError,
    role: "toolResult",
    timestamp: AT + 1,
    toolCallId,
    toolName: "ticket_card",
  });

  it("maps a shown card in call order with the asks, a refused or streaming one to a tool line, as the server does", () => {
    expect(
      messageEntries(reported).map((e) => [e.role, e.text, e.call?.id ?? null, e.card ?? null]),
    ).toEqual([
      ["assistant", "Two merged.", null, null],
      ["card", "ready: process-footprint", "c1", { kind: "ready", slugs: ["process-footprint"] }],
      ["ask", yesNo("Upgrade now?"), "c2", null],
      [
        "card",
        "upgrade: install-cats, backup-host-key",
        "c3",
        { kind: "upgrade", slugs: ["install-cats", "backup-host-key"] },
      ],
      ["tool", "ticket_card", "c4", null],
      ["tool", "ticket_card", "c5", null],
    ]);
    expect(messageEntries(result("c1", false))).toEqual([]);
    expect(messageEntries(result("c4", true)).map((e) => e.role)).toEqual(["result"]);
  });

  it("keeps a live card in the session's turn, and hands it over to its persisted entry", () => {
    const live = fold(
      initial([entry({ key: "u:1", role: "user", text: "status?" })]),
      agentFrame(1, { message: reported, messageId: "m1", type: "message_end" }),
      AT,
    );
    const roleOf = (r: Spoken | ToolGroup) => (r.kind === "group" ? "group" : r.entry.role);
    const shape = turnsOf(groupRows(drawnRows(live), false)).map((t) => {
      if (t.kind === "one") {
        return t.row.entry.role;
      }
      return t.rows.map(roleOf);
    });
    expect(shape).toEqual(["user", ["assistant", "card", "card", "group"]]);
    const liveKeys = drawnRows(live).map((r) => r.key);
    let state = live;
    for (const [i, e] of messageEntries(reported).entries()) {
      state = fold(state, entryFrame("c1", { ...e, id: "e1", ts: `t${i}` }), AT);
    }
    expect(state.live).toEqual([]);
    expect(drawnRows(state).map((r) => r.key)).toEqual(liveKeys);
  });
});

describe("web search", () => {
  // The same message as `crates/overlord/tests/it/api_events.rs`'s web search test, drawn alike.
  const citation = {
    cited_text: "Tokio v1.54.1 Latest",
    encrypted_index: "aWR4",
    title: "Releases · tokio-rs/tokio",
    type: "web_search_result_location",
    url: "https://github.com/tokio-rs/tokio/releases",
  };
  const blocks = [
    { text: "Searching.", type: "text" },
    {
      id: "srvtoolu_1",
      input: { query: "latest tokio release" },
      name: "web_search",
      type: "server_tool_use",
    },
    {
      content: [
        {
          encrypted_content: "ZW5j",
          page_age: "1 day ago",
          title: "Releases · tokio-rs/tokio",
          type: "web_search_result",
          url: "https://github.com/tokio-rs/tokio/releases",
        },
        {
          encrypted_content: "ZW5jMg==",
          title: "tokio - crates.io",
          type: "web_search_result",
          url: "https://crates.io/crates/tokio",
        },
      ],
      tool_use_id: "srvtoolu_1",
      type: "web_search_tool_result",
    },
    { citations: [citation], text: "Tokio 1.54.1", type: "text" },
    { citations: [citation], text: " is the latest release.", type: "text" },
    {
      id: "srvtoolu_2",
      input: { query: "tokio lts" },
      name: "web_search",
      type: "server_tool_use",
    },
    {
      content: { error_code: "max_uses_exceeded", type: "web_search_tool_result_error" },
      tool_use_id: "srvtoolu_2",
      type: "web_search_tool_result",
    },
  ];
  const searched = { content: blocks, role: "assistant", stopReason: "stop", timestamp: AT };
  const expected = [
    ["assistant", "Searching.\nTokio 1.54.1 is the latest release.", null, null],
    ["tool", "web_search: latest tokio release", "srvtoolu_1", null],
    [
      "result",
      "[1] Releases · tokio-rs/tokio\n    https://github.com/tokio-rs/tokio/releases\n[2] tokio - crates.io\n    https://crates.io/crates/tokio",
      "srvtoolu_1",
      false,
    ],
    ["tool", "web_search: tokio lts", "srvtoolu_2", null],
    ["result", "max_uses_exceeded", "srvtoolu_2", true],
  ];
  const drawn = (entries: readonly TranscriptEntry[]) =>
    entries.map((e) => [e.role, e.text, e.call?.id ?? null, e.error ?? null]);

  it("draws each search as its query paired with its numbered pages, a failed one as failed", () => {
    const entries = messageEntries(searched);
    expect(drawn(entries)).toEqual(expected);
    expect(entries.filter((e) => e.call !== undefined).map((e) => e.call?.name)).toEqual([
      "web_search",
      "web_search",
      "web_search",
      "web_search",
    ]);
    const rows = drawnRows(initial(entries.map((e, i) => ({ ...e, id: "e1", ts: `t${i}` }))));
    expect(
      rows.map((r) =>
        r.kind === "call" ? [r.kind, r.line, r.result, r.error] : [r.kind, null, null, null],
      ),
    ).toEqual([
      ["message", null, null, null],
      ["call", "web_search: latest tokio release", expected[2]?.[1], false],
      ["call", "web_search: tokio lts", "max_uses_exceeded", true],
    ]);
  });

  it("joins a message's words with line breaks when none is cited", () => {
    const plain = {
      content: [
        { text: "one", type: "text" },
        { citations: [], text: "two", type: "text" },
      ],
      role: "assistant",
      timestamp: AT,
    };
    expect(drawn(messageEntries(plain))).toEqual([["assistant", "one\ntwo", null, null]]);
  });

  it("draws a search while its message streams, then as its end carries it", () => {
    const update = (seq: number, assistantMessageEvent: Record<string, unknown>) =>
      agentFrame(seq, {
        assistantMessageEvent: { type: "server_block_end", ...assistantMessageEvent },
        message: { role: "assistant" },
        messageId: "msg-1",
        type: "message_update",
      });
    let state = initial([]);
    state = fold(state, agentFrame(1, { message, messageId: "msg-1", type: "message_start" }), AT);
    state = fold(
      state,
      update(2, { block: { text: "", type: "text" }, contentIndex: 0, type: "text_start" }),
      AT,
    );
    state = fold(state, update(3, { block: blocks[1], contentIndex: 1 }), AT);
    state = fold(state, update(4, { block: blocks[2], contentIndex: 2 }), AT);
    const live = drawnRows(state).flatMap((r) => (r.kind === "call" ? [[r.line, r.result]] : []));
    expect(live).toEqual([["web_search: latest tokio release", expected[2]?.[1]]]);
    // A cited text's end carries its citations: its fragments join live as they will persisted.
    const textEnd = (seq: number, at: number, content: string) =>
      update(seq, { block: blocks[at], content, contentIndex: at, type: "text_end" });
    state = fold(state, textEnd(5, 0, "Searching."), AT);
    state = fold(state, textEnd(6, 3, "Tokio 1.54.1"), AT);
    state = fold(state, textEnd(7, 4, " is the latest release."), AT);
    const said = liveEntries(state).find((l) => l.entry.role === "assistant")?.entry.text;
    expect(said).toEqual(expected[0]?.[1]);
    state = fold(
      state,
      agentFrame(8, { message: searched, messageId: "msg-1", type: "message_end" }),
      AT,
    );
    expect(drawn(liveEntries(state).map((l) => l.entry))).toEqual(expected);
  });
});

describe("parseFrame", () => {
  it("parses the agent events the chat folds, keeping their other fields", () => {
    const data = {
      message: { role: "user", timestamp: AT },
      messageId: "msg-1",
      type: "message_start",
      x: 1,
    };
    expect(parseFrame("agent", "42.1", JSON.stringify(data))).toEqual({
      frame: { data, event: "agent", id: "42.1" },
      ok: true,
    });
  });

  it("passes any other agent event as null", () => {
    expect(parseFrame("agent", "42.2", JSON.stringify({ type: "turn_start" }))).toEqual({
      frame: { data: null, event: "agent", id: "42.2" },
      ok: true,
    });
  });

  it("refuses a frame that does not fit, and data that is not JSON", () => {
    expect(parseFrame("overlord", "", JSON.stringify({ type: "hello" })).ok).toBe(false);
    expect(
      parseFrame("agent", "42.3", JSON.stringify({ messageId: "msg-1", type: "message_end" })).ok,
    ).toBe(false);
    expect(parseFrame("entry", "1:1:", "{").ok).toBe(false);
  });
});

describe("a streamed message's updates", () => {
  /** The message started empty, then `update` arrives for it: what the chat then draws of it. */
  function folded(update: AgentDelta, started: AgentMessage = message): string[] {
    let state = initial([]);
    state = fold(
      state,
      agentFrame(1, { message: started, messageId: "msg-1", type: "message_start" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(2, {
        assistantMessageEvent: update,
        message: { role: "assistant" },
        messageId: "msg-1",
        type: "message_update",
      }),
      AT,
    );
    return shown(state);
  }

  const whole = { ...message, content: [{ text: "the whole", type: "text" }] };

  it("replaces the message with the whole one a start or a done carries", () => {
    expect(folded({ message: whole, type: "start" })).toEqual(["assistant:the whole"]);
    expect(folded({ message: whole, type: "done" })).toEqual(["assistant:the whole"]);
  });

  it("keeps the message when a start or a done carries none", () => {
    const said = { ...message, content: [{ text: "so far", type: "text" }] };
    expect(folded({ type: "done" }, said)).toEqual(["assistant:so far"]);
  });

  it("replaces the message with the error it ended on", () => {
    const failed = { ...message, content: [], errorMessage: "rate limited", stopReason: "error" };
    expect(folded({ error: failed, type: "error" })).toEqual(["notice:rate limited"]);
  });

  it("leaves the message alone for a delta that names no block, or a kind it does not know", () => {
    const said = { ...message, content: [{ text: "so far", type: "text" }] };
    expect(folded({ delta: "ignored", type: "text_delta" }, said)).toEqual(["assistant:so far"]);
    expect(folded({ contentIndex: 0, delta: "x", type: "mystery_delta" }, said)).toEqual([
      "assistant:so far",
    ]);
  });

  it("grows a thinking block and a tool call's arguments as they stream", () => {
    const state = (updates: AgentDelta[]) => {
      let folded = initial([]);
      folded = fold(
        folded,
        agentFrame(1, { message, messageId: "msg-1", type: "message_start" }),
        AT,
      );
      updates.forEach((update, i) => {
        folded = fold(
          folded,
          agentFrame(i + 2, {
            assistantMessageEvent: update,
            message: { role: "assistant" },
            messageId: "msg-1",
            type: "message_update",
          }),
          AT,
        );
      });
      return shown(folded);
    };
    expect(
      state([
        { block: { thinking: "", type: "thinking" }, contentIndex: 0, type: "thinking_start" },
        { contentIndex: 0, delta: "Look", type: "thinking_delta" },
        { contentIndex: 0, delta: "ing", type: "thinking_delta" },
      ]),
    ).toEqual(["thinking:Looking"]);
    expect(
      state([
        {
          block: { arguments: "", name: "bash", type: "toolCall" },
          contentIndex: 0,
          type: "toolcall_start",
        },
        { contentIndex: 0, delta: '{"command":', type: "toolcall_delta" },
        { contentIndex: 0, delta: '"ls"}', type: "toolcall_delta" },
      ]),
    ).toEqual(["tool:bash: ls"]);
  });
});

describe("messageEntries", () => {
  const draw = (m: AgentMessage) => messageEntries(m).map((e) => [e.role, e.text]);

  it("ends a turn that stopped early with a notice of why, or of the stop itself", () => {
    const stopped = { ...message, content: [{ text: "half", type: "text" }] };
    expect(draw({ ...stopped, stopReason: "aborted" })).toEqual([
      ["assistant", "half"],
      ["notice", "aborted"],
    ]);
    expect(draw({ ...stopped, errorMessage: "  overloaded \n", stopReason: "error" })).toEqual([
      ["assistant", "half"],
      ["notice", "overloaded"],
    ]);
    expect(draw({ ...stopped, errorMessage: "  ", stopReason: "error" })).toEqual([
      ["assistant", "half"],
      ["notice", "error"],
    ]);
    expect(draw({ ...stopped, stopReason: "stop" })).toEqual([["assistant", "half"]]);
  });

  it("draws an injected message the agent shows as a notice, trimmed, and one it hides as nothing", () => {
    const injected = {
      content: " heads up ",
      customType: "harness",
      role: "custom",
      timestamp: AT,
    };
    expect(draw({ ...injected, display: true })).toEqual([["notice", "heads up"]]);
    expect(draw({ ...injected, display: false })).toEqual([]);
    expect(draw(injected)).toEqual([]);
    expect(draw({ ...injected, content: "   ", display: true })).toEqual([]);
    expect(draw({ ...injected, content: [{ text: "x", type: "text" }], display: true })).toEqual(
      [],
    );
  });

  it("draws an IRC message from its label, else its numbered sender, and one with no words as a notice", () => {
    const irc = (details: unknown, content = "<irc>wrapped</irc>") =>
      draw({
        content,
        customType: "irc:incoming",
        details,
        display: true,
        role: "custom",
        timestamp: AT,
      });
    expect(irc({ from: "87701", fromLabel: "overlord", message: " hi " })).toEqual([["irc", "hi"]]);
    const sender = (details: unknown) =>
      messageEntries({
        content: "x",
        customType: "irc:incoming",
        details,
        display: true,
        role: "custom",
        timestamp: AT,
      }).map((e) => e.from);
    expect(sender({ fromLabel: "overlord", message: "hi" })).toEqual(["overlord"]);
    expect(sender({ from: "87701", message: "hi" })).toEqual(["agent 87701"]);
    expect(sender({ message: "hi" })).toEqual(["agent ?"]);
    expect(irc({ from: "87701" })).toEqual([["notice", "<irc>wrapped</irc>"]]);
  });

  it("draws a typed skill as the words the user typed, named, and as no words when its details hold none", () => {
    const skill = (details: unknown) =>
      messageEntries({
        content: "the skill's own text",
        customType: "skill-prompt",
        details,
        display: true,
        role: "custom",
        timestamp: AT,
      }).map((e) => [e.role, e.text, e.skill]);
    expect(skill({ args: " babiou ", name: " voice " })).toEqual([
      ["user", "/skill:voice babiou", "voice"],
    ]);
    expect(skill(undefined)).toEqual([["user", "", undefined]]);
  });

  it("keeps a skill where the user typed it: the agent's prompt is the text, never hoisted to the front", () => {
    const skill = (details: unknown) =>
      messageEntries({
        content: "the skill's own text",
        customType: "skill-prompt",
        details,
        display: true,
        role: "custom",
        timestamp: AT,
      }).map((e) => [e.text, e.skill]);
    expect(
      skill({
        args: "Use to improve this screen.",
        name: "impeccable",
        prompt: "Use /skill:impeccable  to improve this screen.",
      }),
    ).toEqual([["Use /skill:impeccable  to improve this screen.", "impeccable"]]);
  });

  it("draws a result by its call, with no text when it has no content, and none when it names no call", () => {
    const result = (m: Partial<AgentMessage>) =>
      messageEntries({ role: "toolResult", timestamp: AT, ...m }).map((e) => [
        e.role,
        e.call?.id,
        e.call?.name,
        e.text,
        e.error,
      ]);
    expect(result({ content: "ok", toolCallId: "c1", toolName: "bash" })).toEqual([
      ["result", "c1", "bash", "ok", false],
    ]);
    expect(result({ isError: true, toolCallId: "c1" })).toEqual([["result", "c1", "", "", true]]);
    expect(result({ content: "orphan" })).toEqual([]);
  });

  it("draws an assistant's calls as tool lines: its call, a server tool's, and none for a nameless one", () => {
    const lines = (content: AgentMessage["content"]) =>
      messageEntries({ content, role: "assistant", timestamp: AT }).map((e) => [e.role, e.text]);
    expect(
      lines([
        { arguments: { command: "ls\nmore" }, id: "c1", name: "bash", type: "toolCall" },
        { id: "s1", input: { query: "rust" }, name: "web_search", type: "server_tool_use" },
        { arguments: {}, id: "c2", name: "", type: "toolCall" },
        { arguments: '{"path":"a.ts"}', id: "c3", name: "read", type: "toolCall" },
        { arguments: "{broken", id: "c4", name: "grep", type: "toolCall" },
      ]),
    ).toEqual([
      ["tool", "bash: ls"],
      ["tool", "web_search: rust"],
      ["tool", "read: a.ts"],
      ["tool", "grep"],
    ]);
  });

  it("draws an assistant's thinking before its words, and a user's image with no words", () => {
    expect(
      messageEntries({
        content: [
          { thinking: " hmm ", type: "thinking" },
          { thinking: "  ", type: "thinking" },
          { text: "done", type: "text" },
        ],
        role: "assistant",
        timestamp: AT,
      }).map((e) => [e.role, e.text]),
    ).toEqual([
      ["thinking", "hmm"],
      ["assistant", "done"],
    ]);
    const [sent] = messageEntries({
      content: [{ data: "AAAA", mimeType: "image/png", type: "image" }],
      role: "user",
      steering: true,
      timestamp: AT,
    });
    expect(sent).toMatchObject({
      images: [{ data: "AAAA", mimeType: "image/png" }],
      role: "user",
      steering: true,
      text: "",
    });
  });

  it("carries a message the agent is writing to another agent, by pid or by name, as the server will read it", () => {
    const writes = messageEntries({
      content: [
        {
          arguments: { content: "Done.", path: "agent://75372" },
          id: "c1",
          name: "write",
          type: "toolCall",
        },
        {
          arguments: { content: "Review it.", path: "agent://ReviewOverlord52" },
          id: "c2",
          name: "write",
          type: "toolCall",
        },
      ],
      role: "assistant",
      timestamp: AT,
    });
    expect(writes.map((e) => [e.text, e.sent, e.sent_named])).toEqual([
      ["write: agent://75372", { pid: 75372, text: "Done." }, undefined],
      [
        "write: agent://ReviewOverlord52",
        undefined,
        { name: "ReviewOverlord52", text: "Review it." },
      ],
    ]);
  });

  it("draws nothing for a message of any other role", () => {
    expect(draw({ content: "ran ls", role: "bashExecution", timestamp: AT })).toEqual([]);
  });

  it("keys a message as the agent does, and a result by its call too", () => {
    const keys = (m: AgentMessage) => messageEntries(m).map((e) => e.key);
    expect(keys({ content: "hi", role: "user", timestamp: AT })).toEqual([`user:${AT}`]);
    expect(
      keys({
        content: "ok",
        role: "toolResult",
        timestamp: AT,
        toolCallId: "c1",
        toolName: "bash",
      }),
    ).toEqual([`toolResult:${AT}:c1`]);
    expect(keys({ content: "hi", role: "user" })).toEqual([null]);
  });
});

describe("catching up from a transcript read", () => {
  it("preserves entry order, different origins, and a live message until all its parts arrive", () => {
    const history = entry({ key: "user:1", role: "user", text: "hello" });
    const fromStream = entry({ key: "assistant:2", text: "already streamed" });
    const thinking = entry({ role: "thinking", text: "first part" });
    const reply = entry({ text: "second part" });
    const notice = entry({ key: null, role: "notice", text: "between parts" });
    const before = fold(
      fold(initial([history]), entryFrame("2:2:stream", fromStream), AT),
      agentFrame(1, {
        type: "message_end",
        messageId: "msg",
        message: {
          ...message,
          content: [
            { type: "thinking", thinking: thinking.text },
            { type: "text", text: reply.text },
          ],
        },
      }),
      AT,
    );

    const partial = resync(before, [thinking, fromStream, notice]);
    expect(partial.entries).toEqual([history, fromStream, thinking, notice]);
    expect(drawnRows(partial).at(-1)).toMatchObject({
      kind: "message",
      entry: { text: reply.text },
    });

    const finished = resync(partial, [reply, fromStream]);
    expect(finished.entries).toEqual([history, fromStream, thinking, notice, reply]);
    expect(liveEntries(finished)).toEqual([]);
    expect(before.entries).toEqual([history, fromStream]);
    expect(resync(finished, [fromStream])).toBe(finished);
  });

  it("replaces only the committed live passes covered by the catch-up lines", () => {
    const finished = (seq: number, errorMessage?: string) =>
      agentFrame(seq, { type: "manual_compaction_end", aborted: false, errorMessage });
    const before = [finished(1), finished(2, "Timed out"), finished(3), finished(4)].reduce(
      (chat, frame) => fold(chat, frame, AT),
      initial([]),
    );
    const recorded = (id: string) =>
      entry({ id, role: "compaction", key: null, compaction: { outcome: "done" } });
    const read = resync(before, [recorded("e1"), recorded("e2")]);
    expect(read.entries.map((row) => row.id)).toEqual(["e1", "e2"]);
    expect(read.compactions.map(({ key, outcome }) => [key, outcome])).toEqual([
      ["compaction:2", "failed"],
      ["compaction:4", "done"],
    ]);
  });

  it("does not revisit the held transcript for every accepted entry", () => {
    const visitCount = (size: number) => {
      let visits = 0;
      const chat = initial(
        Array.from({ length: size }, (_, i) => ({
          ...entry(),
          get key() {
            visits += 1;
            return `held:${i}`;
          },
        })),
      );
      visits = 0;
      const read = Array.from({ length: size }, (_, i) => entry({ key: `read:${i}` }));
      expect(resync(chat, read).entries).toHaveLength(size * 2);
      return visits;
    };
    expect(visitCount(32)).toBeLessThanOrEqual(32);
    expect(visitCount(64)).toBeLessThanOrEqual(64);
  });
});

describe("compaction", () => {
  it("folds an automatic pass: a running row, then its outcome and counts", () => {
    let state = fold(
      initial([]),
      agentFrame(1, { type: "auto_compaction_start", reason: "threshold", action: "context-full" }),
      AT,
    );
    const running = state.compactions.filter((c) => c.outcome === "running");
    expect(running).toHaveLength(1);
    expect(running[0]).toMatchObject({ method: "soft", reason: "threshold", startedAt: AT });
    // The running pass draws a compaction row.
    expect(drawnRows(state).map((r) => (r.kind === "message" ? r.entry.role : null))).toContain(
      "compaction",
    );
    state = fold(
      state,
      agentFrame(2, {
        type: "auto_compaction_end",
        action: "context-full",
        aborted: false,
        willRetry: false,
        result: { firstKeptEntryId: "e9", summary: "s", tokensBefore: 48_210 },
      }),
      AT + 5_000,
    );
    expect(state.compactions).toHaveLength(1);
    expect(state.compactions[0]).toMatchObject({
      endedAt: AT + 5_000,
      method: "soft",
      outcome: "done",
      tokensBefore: 48_210,
    });
  });

  it("folds a manual pass, naming the mode of a `/compact <mode>`", () => {
    let state = fold(
      initial([]),
      agentFrame(1, { type: "manual_compaction_start", mode: "handoff" }),
      AT,
    );
    expect(state.compactions[0]).toMatchObject({ mode: "handoff", reason: "manual" });
    state = fold(
      state,
      agentFrame(2, {
        type: "manual_compaction_end",
        aborted: false,
        skipped: true,
        errorMessage: "Already compacted",
      }),
      AT,
    );
    expect(state.compactions[0]).toMatchObject({
      error: "Already compacted",
      outcome: "skipped",
    });
  });

  it("shows an aborted and a failed pass, never silently", () => {
    let aborted = fold(
      initial([]),
      agentFrame(1, { type: "auto_compaction_start", reason: "overflow", action: "shake" }),
      AT,
    );
    aborted = fold(
      aborted,
      agentFrame(2, {
        type: "auto_compaction_end",
        action: "shake",
        aborted: true,
        willRetry: false,
      }),
      AT,
    );
    expect(aborted.compactions[0]).toMatchObject({ method: "shake", outcome: "aborted" });

    let failed = fold(
      initial([]),
      agentFrame(1, { type: "auto_compaction_start", reason: "idle", action: "handoff" }),
      AT,
    );
    failed = fold(
      failed,
      agentFrame(2, {
        type: "auto_compaction_end",
        action: "handoff",
        aborted: false,
        willRetry: true,
        errorMessage: "Handoff timed out after 30s",
      }),
      AT,
    );
    expect(failed.compactions[0]).toMatchObject({
      error: "Handoff timed out after 30s",
      outcome: "failed",
      willRetry: true,
    });
  });

  it("drops a live pass once its committed entry lands", () => {
    let state = fold(
      initial([]),
      agentFrame(1, { type: "auto_compaction_start", reason: "idle", action: "soft" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(2, {
        type: "auto_compaction_end",
        action: "soft",
        aborted: false,
        willRetry: false,
      }),
      AT,
    );
    expect(state.compactions).toHaveLength(1);
    state = fold(
      state,
      entryFrame("100:9:e1", {
        at: AT,
        compaction: { method: "soft", outcome: "done", tokens_before: 100 },
        id: "e1",
        key: null,
        role: "compaction",
        text: "",
        ts: null,
      }),
      AT,
    );
    // The committed line draws it now: the live pass is gone.
    expect(state.compactions).toHaveLength(0);
    expect(state.entries.at(-1)?.role).toBe("compaction");
  });

  it("a committed line drops one pass, never a later one whose own line has not arrived", () => {
    let state = fold(
      initial([]),
      agentFrame(1, { type: "auto_compaction_start", reason: "threshold", action: "context-full" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(2, {
        type: "auto_compaction_end",
        action: "context-full",
        aborted: false,
        willRetry: false,
      }),
      AT,
    );
    // Pass 1's committed line lands and draws it; its live row drops.
    state = fold(
      state,
      entryFrame("100:9:e1", {
        at: AT,
        compaction: { method: "soft", outcome: "done" },
        id: "e1",
        key: null,
        role: "compaction",
        text: "",
        ts: null,
      }),
      AT,
    );
    expect(state.compactions).toHaveLength(0);
    // Pass 2 runs and commits; its own line has not arrived.
    state = fold(
      state,
      agentFrame(3, { type: "auto_compaction_start", reason: "idle", action: "handoff" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(4, {
        type: "auto_compaction_end",
        action: "handoff",
        aborted: false,
        willRetry: false,
      }),
      AT,
    );
    // Pass 1's committed line must not drop pass 2's done row, which still needs its row until its line lands.
    expect(state.compactions.filter((c) => c.outcome === "done")).toHaveLength(1);
  });

  it("carries the end event's summary onto the committed live row, before its line lands", () => {
    let state = fold(
      initial([]),
      agentFrame(1, { type: "auto_compaction_start", reason: "threshold", action: "context-full" }),
      AT,
    );
    state = fold(
      state,
      agentFrame(2, {
        type: "auto_compaction_end",
        action: "context-full",
        aborted: false,
        willRetry: false,
        result: { summary: "the summary the pass left", tokensBefore: 48_210 },
      }),
      AT,
    );
    // The live row carries the summary the result reported: the persisted line has not landed yet.
    expect(state.compactions[0]).toMatchObject({
      outcome: "done",
      summary: "the summary the pass left",
      tokensBefore: 48_210,
    });
    expect(liveEntry(state.compactions[0])).toMatchObject({
      compaction: { outcome: "done", summary: "the summary the pass left" },
    });
  });

  it("stands a live pass in only for a page that drew none, never beside one", () => {
    const fresh = initial([]);
    expect(needsCompactionStandIn(fresh, true)).toBe(true);
    // The status cleared: no stand-in.
    expect(needsCompactionStandIn(fresh, false)).toBe(false);
    // A pass this page drew (a start event folded) is its own row: the lagging flag adds no second.
    const ran = fold(
      fresh,
      agentFrame(1, { type: "auto_compaction_start", reason: "threshold", action: "context-full" }),
      AT,
    );
    expect(needsCompactionStandIn(ran, true)).toBe(false);
    // A committed line in the read is an older, unrelated pass (a running one writes none): the running pass still
    // needs its row, so the stand-in stands.
    const read = fold(
      fresh,
      entryFrame("100:9:e1", {
        at: AT,
        compaction: { method: "soft", outcome: "done" },
        id: "e1",
        key: null,
        role: "compaction",
        text: "",
        ts: null,
      }),
      AT,
    );
    expect(needsCompactionStandIn(read, true)).toBe(true);
    // A pass this page committed (its line read after it folded the end event) is drawn: no stand-in.
    const committed = fold(
      fold(
        ran,
        agentFrame(2, {
          type: "auto_compaction_end",
          action: "context-full",
          aborted: false,
          willRetry: false,
        }),
        AT + 5_000,
      ),
      entryFrame("100:9:e1", {
        at: AT,
        compaction: { method: "soft", outcome: "done" },
        id: "e1",
        key: null,
        role: "compaction",
        text: "",
        ts: null,
      }),
      AT + 5_000,
    );
    expect(needsCompactionStandIn(committed, true)).toBe(false);
  });
});
