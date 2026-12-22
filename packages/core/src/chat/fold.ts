/**
 * The chat's state, folded from the transcript read and the frames of `GET /api/sessions/{id}/events`. overlordd joins the
 * two so each message reaches the page once (`crates/overlord/src/api/events.rs`); this side keeps that promise when frames repeat
 * (a reconnect, a message streamed live whose entry then arrives): persisted entries are deduped by key, a live
 * message lives only until its entry arrives.
 */

import type {
  AgentBlock,
  AgentDelta,
  AgentEvent,
  AgentMessage,
  SessionEventFrame,
  TranscriptEntry,
} from "@overlord/api/events";
import { z } from "zod";
import { ASK, formProblem } from "./ask";
import { foldCompaction, isCompactionEvent, type LiveCompaction, liveEntry } from "./compaction";
import { type IrcSent, type IrcTo, ircSentOf } from "./irc";
import { chatLensOf, LENS_SET_TOOLS, QUESTION_TOOLS } from "./lens-call";
import { type Card, cardLine, cardOf, TICKET_CARD } from "./ticket-card";

/** Pictures as an entry carries them: base64 and their type. */
export type Images = NonNullable<TranscriptEntry["images"]>;

export type Queue = { readonly steering: readonly string[]; readonly followUp: readonly string[] };

/** A message the agent is streaming, rebuilt from its `message_*` frames until its persisted entry arrives. */
export type LiveMessage = {
  readonly messageId: string;
  /** `entryKey` of the message: `<role>:<timestamp>`, plus `:<toolCallId>` for a tool result. */
  readonly key: string | null;
  readonly message: AgentMessage;
};

/** One tool run as `tool_execution_*` report it. */
export type ToolRun = {
  readonly name: string;
  readonly args: unknown;
  /** The result's text: the partial one while it runs, the final one once done. */
  readonly result: string | null;
  /** The result's pictures, as `result`. */
  readonly images: Images;
  readonly isError: boolean;
  /** The call returned. */
  readonly done: boolean;
  /** The call returned, but the job it backgrounded still runs; its last update (`completed`, …) ends it. */
  readonly background: boolean;
};

export type ChatState = {
  /** Persisted entries, in order: the transcript read, then each `entry` frame. */
  readonly entries: readonly TranscriptEntry[];
  /** Where each key already drawn came from: `history` for the transcript read, else its `entry` frame's id. */
  readonly origins: ReadonlyMap<string, string>;
  readonly live: readonly LiveMessage[];
  readonly tools: ReadonlyMap<string, ToolRun>;
  readonly busy: boolean;
  readonly queue: Queue;
  /** When the agent started the running turn, by this page's clock (epoch ms); null when idle, or joined mid-turn. */
  readonly startedAt: number | null;
  /** Why the stream was reset: the page reads the transcript again and joins anew. */
  readonly reset: string | null;
  /**
   * omp's next-message offer, most likely first; null when it holds none (retired when a turn began), undefined while
   * this stream has said nothing of it.
   */
  readonly prediction: readonly string[] | null | undefined;
  /**
   * The compaction passes this stream saw, oldest first: a running one, and the ones that ended without a persisted
   * line (an aborted, skipped or failed pass writes none). A committed pass goes once its `compaction` entry arrives.
   */
  readonly compactions: readonly LiveCompaction[];
  /** The counter a compaction's key is built from, so a repeated start gets a fresh row. */
  readonly compactionSeq: number;
};

const HISTORY = "history";

/** One row the transcript draws: a thinking block, a tool line with its result folded in, or a message. */
export type DrawnRow =
  | {
      readonly kind: "thinking";
      readonly key: string;
      readonly text: string;
      /** When the agent wrote it, epoch ms; null when the line carries no time. */
      readonly at: number | null;
    }
  | {
      readonly kind: "call";
      readonly key: string;
      /** The tool's name, e.g. `bash`. */
      readonly name: string;
      readonly line: string;
      /** The message a `write` to another agent sent, with its recipient: its words are not in the tool line. */
      readonly sent: IrcSent | null;
      readonly error: boolean;
      readonly result: string | null;
      /** The result's pictures: its persisted entry's, else the live run's. */
      readonly images: Images;
      readonly run: ToolRun | undefined;
      /** When the call was made, and when its result came; epoch ms, null when unknown or still running. */
      readonly at: number | null;
      readonly ended: number | null;
    }
  | { readonly kind: "message"; readonly key: string; readonly entry: TranscriptEntry };

/** A tool line with its result folded in: the call's entry (or the result's, when the call is out of view). */
function callRow({
  call,
  entry,
  key,
  result,
  run,
}: {
  readonly call: NonNullable<TranscriptEntry["call"]>;
  readonly entry: TranscriptEntry;
  readonly key: string;
  readonly result: TranscriptEntry | undefined;
  readonly run: ToolRun | undefined;
}): Extract<DrawnRow, { kind: "call" }> {
  return {
    at: entry.at ?? null,
    ended: result?.at ?? null,
    error: result?.error === true || run?.isError === true,
    images: result?.images ?? run?.images ?? [],
    key,
    kind: "call",
    line: entry.role === "tool" ? entry.text : call.name,
    name: call.name,
    result: result?.text ?? run?.result ?? null,
    run,
    sent: entry.sent ?? entry.sent_named ?? ircSentOf(call.name, run?.args),
  };
}

/**
 * Each persisted entry's last drawn row, with what it was drawn from: a frame that changes nothing of it hands back the
 * same object, so the memoized group and message under it skip their render. Live entries are new objects every frame
 * and are never kept.
 */
const drawnOf = new WeakMap<
  TranscriptEntry,
  {
    readonly key: string;
    readonly result: TranscriptEntry | undefined;
    readonly run: ToolRun | undefined;
    readonly row: DrawnRow;
  }
>();

/** One entry's row: the persisted entry's previous row when its key, result and tool run are unchanged. */
function rowOf(
  entry: TranscriptEntry,
  key: string,
  live: boolean,
  found: { readonly result: TranscriptEntry | undefined; readonly run: ToolRun | undefined },
): DrawnRow {
  const kept = live ? undefined : drawnOf.get(entry);
  if (
    kept !== undefined &&
    kept.key === key &&
    kept.result === found.result &&
    kept.run === found.run
  ) {
    return kept.row;
  }
  const call = entry.call;
  let row: DrawnRow = { entry, key, kind: "message" };
  if (entry.role === "thinking") {
    row = { at: entry.at ?? null, key, kind: "thinking", text: entry.text };
  } else if ((entry.role === "tool" || entry.role === "result") && call !== undefined) {
    row = callRow({ call, entry, key, ...found });
  }
  if (!live) {
    drawnOf.set(entry, { key, row, ...found });
  }
  return row;
}

/**
 * What the transcript draws: persisted entries then the live ones, each tool line and its result folded into one row,
 * and every row keyed so a repeated frame redraws nothing new. A live message's rows take the keys its persisted
 * entries will have (both key on `entryKey`), so the end of a turn keeps every row mounted: an open tool call stays
 * open and focus stays put. A result whose call is out of view draws alone; a question to the owner (`asksTheOwner`)
 * draws nothing.
 */
export function drawnRows(state: ChatState): readonly DrawnRow[] {
  const rows = [
    ...state.entries.map((entry) => ({
      entry,
      live: false,
      scope: entry.key ?? entry.id ?? "notice",
    })),
    ...liveEntries(state).map(({ entry, messageId }) => ({
      entry,
      live: true,
      scope: entry.key ?? `live:${messageId}`,
    })),
    // The compaction passes this stream saw: a running one, and the ended passes that wrote no line. Each is its own
    // row at the end of the conversation, the newest last, drawn like any other `compaction` entry.
    ...state.compactions.map((pass) => ({
      entry: liveEntry(pass),
      live: true,
      scope: pass.key,
    })),
  ];
  const results = new Map<string, TranscriptEntry>();
  const called = new Set<string>();
  for (const { entry } of rows) {
    if (entry.call !== undefined) {
      if (entry.role === "result") {
        results.set(entry.call.id, entry);
      } else if (entry.role === "tool") {
        called.add(entry.call.id);
      }
    }
  }
  const seen = new Map<string, number>();
  const persisted = new Set<string>();
  const out: DrawnRow[] = [];
  for (const { entry, live, scope } of rows) {
    const base = `${scope}:${entry.role}:${entry.call?.id ?? ""}`;
    // Counted apart, so a live row and the persisted entry it becomes get the same key.
    const count = `${live ? "live" : "persisted"}|${base}`;
    const n = seen.get(count) ?? 0;
    seen.set(count, n + 1);
    const key = `${base}:${n}`;
    // A message part of whose entries arrived: those are drawn persisted, the rest still live.
    if (live && persisted.has(key)) {
      continue;
    }
    if (!live) {
      persisted.add(key);
    }
    if (entry.role === "result" && entry.call !== undefined && called.has(entry.call.id)) {
      continue;
    }
    if (asksTheOwner(entry)) {
      continue;
    }
    const id = entry.call?.id;
    const found =
      id === undefined || (entry.role !== "tool" && entry.role !== "result")
        ? { result: undefined, run: undefined }
        : { result: results.get(id), run: state.tools.get(id) };
    out.push(rowOf(entry, key, live, found));
  }
  return out;
}

/**
 * An `ask` form: a question to the owner, which waits in the head's Questions list (`features/questions`) and is answered
 * there, never in the chat. The answer comes back as the user's message. A `question` is drawn in the chat at its call
 * (`LensMessage`, the native question card), answerable there while open, and waits in the list as well.
 */
export function asksTheOwner(entry: TranscriptEntry): boolean {
  return entry.role === "ask";
}

/**
 * The thinking and tool calls between two messages, drawn as one line: a run of `thinking` and `call` rows, keyed by
 * its first row's key, which holds while the run grows and when its live rows turn persisted.
 */
export type ToolGroup = {
  readonly kind: "group";
  readonly key: string;
  readonly rows: readonly Exclude<DrawnRow, { kind: "message" }>[];
  readonly thoughts: number;
  readonly calls: number;
  /** Calls per tool, in the order each tool first appears; a message to another agent is no `write` here, see `messaged`. */
  readonly tools: readonly { readonly name: string; readonly count: number }[];
  /** The messages sent to other agents (by the pid or name each went to), in the order each recipient first appears. */
  readonly messaged: readonly { readonly to: IrcTo; readonly count: number }[];
  readonly failed: number;
  /** The turn is running and this group is its tail. */
  readonly live: boolean;
  /** Its first row's time, and the session reply that ended it (else its rows' latest time); epoch ms, null if unknown. */
  readonly from: number | null;
  readonly to: number | null;
};

export type Spoken = Extract<DrawnRow, { kind: "message" }>;
export type ShownRow = Spoken | ToolGroup;

/** What the session said itself: its reply, or an ask, a lens or a ticket card under it. */
function sessionSaid(entry: TranscriptEntry): boolean {
  return (
    entry.role === "assistant" ||
    entry.role === "ask" ||
    entry.role === "card" ||
    entry.role === "lens"
  );
}

/**
 * What the conversation draws, top to bottom: a message sent to the session or a notice on its own, and each run of the
 * session's own rows (its thinking and tool groups, its replies, its asks) as one turn, keyed by its first row.
 */
export type Turn =
  | { readonly kind: "one"; readonly row: Spoken }
  | {
      readonly kind: "session";
      readonly key: string;
      readonly rows: readonly (Spoken | ToolGroup)[];
    };

export function turnsOf(shown: readonly ShownRow[]): readonly Turn[] {
  const out: Turn[] = [];
  let run: (Spoken | ToolGroup)[] = [];
  const close = () => {
    const first = run[0];
    if (first !== undefined) {
      out.push({ key: first.key, kind: "session", rows: run });
    }
    run = [];
  };
  for (const row of shown) {
    if (row.kind === "message" && !sessionSaid(row.entry)) {
      close();
      out.push({ kind: "one", row });
    } else {
      run.push(row);
    }
  }
  close();
  return out;
}

/** The latest time a run of rows carries: a call's result time over its call time; null when none has one. */
function latestOf(run: readonly Exclude<DrawnRow, { kind: "message" }>[]): number | null {
  let end: number | null = null;
  for (const row of run) {
    const at = row.kind === "call" ? (row.ended ?? row.at) : row.at;
    end = at === null ? end : Math.max(end ?? at, at);
  }
  return end;
}

/** The key of the line a running turn draws before its first thinking or tool call. */
export const WORKING_KEY = "working";

/**
 * `drawnRows` with each run of thinking and tool calls folded into one group; a message ends the run before it. A
 * group is live while the session is busy and nothing follows it: a run's own tool runs are no signal, `agent_end`
 * leaves an aborted one undone. A busy turn with nothing of the session's yet (it waits on the model's first token) ends
 * with an empty live group from `startedAt`, so the conversation says at once that the session started.
 */
export function groupRows(
  rows: readonly DrawnRow[],
  busy: boolean,
  startedAt: number | null = null,
): readonly ShownRow[] {
  const out: ShownRow[] = [];
  let run: Exclude<DrawnRow, { kind: "message" }>[] = [];
  /** `next` is the time of the session's reply that ends the run; null when none does (a message to it, or the end). */
  const close = (next: number | null) => {
    const first = run[0];
    if (first === undefined) {
      return;
    }
    const tools = new Map<string, number>();
    const messaged = new Map<string, { to: IrcTo; count: number }>();
    let thoughts = 0;
    let failed = 0;
    for (const row of run) {
      if (row.kind === "thinking") {
        thoughts += 1;
      } else if (row.sent !== null && !row.error) {
        const to: IrcTo = "pid" in row.sent ? { pid: row.sent.pid } : { name: row.sent.name };
        const id = "pid" in to ? `pid:${to.pid}` : `name:${to.name}`;
        const seen = messaged.get(id);
        messaged.set(id, { count: (seen?.count ?? 0) + 1, to });
      } else {
        tools.set(row.name, (tools.get(row.name) ?? 0) + 1);
        failed += row.error ? 1 : 0;
      }
    }
    out.push({
      calls: run.length - thoughts,
      failed,
      from: first.at,
      key: first.key,
      kind: "group",
      live: false,
      messaged: [...messaged.values()],
      rows: run,
      thoughts,
      to: next ?? latestOf(run),
      tools: [...tools].map(([name, count]) => ({ count, name })),
    });
    run = [];
  };
  for (const row of rows) {
    if (row.kind === "message") {
      close(sessionSaid(row.entry) ? (row.entry.at ?? null) : null);
      out.push(row);
    } else {
      run.push(row);
    }
  }
  close(null);
  if (!busy) {
    return out;
  }
  const last = out.at(-1);
  const before = out.at(-2);
  if (last?.kind === "group") {
    // The turn's first group keeps counting from the turn's start, not from its first row's later timestamp.
    const first = before === undefined || (before.kind === "message" && !sessionSaid(before.entry));
    const from =
      first && startedAt !== null && (last.from === null || startedAt < last.from)
        ? startedAt
        : last.from;
    out[out.length - 1] = { ...last, from, live: true };
  } else if (last === undefined || !sessionSaid(last.entry)) {
    out.push({
      calls: 0,
      failed: 0,
      from: startedAt,
      key: WORKING_KEY,
      kind: "group",
      live: true,
      messaged: [],
      rows: [],
      thoughts: 0,
      to: null,
      tools: [],
    });
  }
  return out;
}

/**
 * What a folded group says: `Thought · Messaged Lead · 7 tool calls (bash ×3, read ×4)`. A message to another agent is named by
 * its recipient (`peer` names it, a pid by the session holding it), not counted as a `write`; messages to one session
 * by its pid and by its name count as one recipient.
 */
export function groupLabel(group: ToolGroup, peer: (to: IrcTo) => string): string {
  const parts = group.thoughts > 0 ? ["Thought"] : [];
  if (group.messaged.length > 0) {
    const counts = new Map<string, number>();
    for (const m of group.messaged) {
      const name = peer(m.to);
      counts.set(name, (counts.get(name) ?? 0) + m.count);
    }
    const to = [...counts].map(([name, count]) => (count > 1 ? `${name} ×${count}` : name));
    parts.push(`Messaged ${to.join(", ")}`);
  }
  const others = group.tools.reduce((sum, t) => sum + t.count, 0);
  if (others > 0) {
    const tools = group.tools.map((t) => (t.count > 1 ? `${t.name} ×${t.count}` : t.name));
    parts.push(`${others} tool ${others === 1 ? "call" : "calls"} (${tools.join(", ")})`);
  }
  return parts.join(" · ");
}

/** `2m 14s`, `45s`, `1h 3m`: a span of whole seconds, its two largest units. */
export function span(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) {
    return `${s}s`;
  }
  const m = Math.floor(s / 60);
  if (m < 60) {
    return s % 60 === 0 ? `${m}m` : `${m}m ${s % 60}s`;
  }
  return m % 60 === 0 ? `${Math.floor(m / 60)}h` : `${Math.floor(m / 60)}h ${m % 60}m`;
}

/**
 * What a group's line leads with: `Working for 12s` (`Working` without `now` or a start), `Worked for 2m 14s`, else
 * `Worked` (no times, or under a second).
 */
export function groupTitle(group: ToolGroup, now?: number): string {
  if (group.live) {
    return now === undefined || group.from === null
      ? "Working"
      : `Working for ${span(now - group.from)}`;
  }
  const took = group.from === null || group.to === null ? 0 : group.to - group.from;
  return took < 1000 ? "Worked" : `Worked for ${span(took)}`;
}

export function initial(entries: readonly TranscriptEntry[]): ChatState {
  const origins = new Map<string, string>();
  for (const e of entries) {
    if (e.key !== null) {
      origins.set(e.key, HISTORY);
    }
  }
  return {
    busy: false,
    entries,
    live: [],
    origins,
    compactionSeq: 0,
    compactions: [],
    prediction: undefined,
    queue: { followUp: [], steering: [] },
    reset: null,
    startedAt: null,
    tools: new Map(),
  };
}

/**
 * `state` with `entries`, what the session wrote after the last entry it holds, drawn after: nothing already drawn is
 * touched, and a message the stream drew live goes once all of its persisted entries are in. The re-join that reads
 * what the stream missed keeps `busy`, the queue and the prediction.
 */
export function resync(state: ChatState, entries: readonly TranscriptEntry[]): ChatState {
  return appendEntries(state, HISTORY, entries);
}

/** `state` with `entries`, a page read above the conversation it holds, drawn first: the transcript read's own. */
export function prepend(state: ChatState, entries: readonly TranscriptEntry[]): ChatState {
  if (entries.length === 0) {
    return state;
  }
  const origins = new Map(state.origins);
  for (const e of entries) {
    if (e.key !== null) {
      origins.set(e.key, HISTORY);
    }
  }
  return { ...state, entries: [...entries, ...state.entries], origins };
}

/** `state` after `frame`, which arrived `at` (epoch ms): a turn that starts starts then. */
export function fold(state: ChatState, frame: SessionEventFrame, at: number): ChatState {
  switch (frame.event) {
    case "overlord":
      return frame.data.type === "hello"
        ? {
            ...state,
            busy: frame.data.busy,
            queue: frame.data.queue,
            startedAt: frame.data.busy ? state.startedAt : null,
          }
        : // The conversation stays drawn until the transcript read again replaces it.
          { ...state, reset: frame.data.reason };
    case "entry":
      return appendEntries(state, frame.id, [frame.data]);
    case "agent":
      return frame.data === null ? state : foldAgent(state, frame.data, at);
  }
}

/**
 * Every entry of one message shares its key and source id, so a key repeats only from a different source (the
 * transcript read or an entry frame). Notices and compactions have no key. Copy held entries and origins at most
 * once, and count only accepted arrivals so a catch-up read is linear in what the page held and what it read.
 */
function appendEntries(
  state: ChatState,
  id: string,
  incoming: readonly TranscriptEntry[],
): ChatState {
  let entries: TranscriptEntry[] | undefined;
  let origins: Map<string, string> | undefined;
  let arrived: Map<string, number> | undefined;
  let commits = 0;
  for (const entry of incoming) {
    const key = entry.key;
    const origin = key === null ? id : (origins ?? state.origins).get(key);
    if (origin !== undefined && origin !== id) {
      continue;
    }
    entries ??= state.entries.slice();
    entries.push(entry);
    if (entry.role === "compaction") {
      commits += 1;
    }
    if (key === null) {
      continue;
    }
    if (origin === undefined) {
      origins ??= new Map(state.origins);
      origins.set(key, id);
    }
    if (state.live.length > 0) {
      arrived ??= new Map();
      arrived.set(key, (arrived.get(key) ?? 0) + 1);
    }
  }
  if (entries === undefined) {
    return state;
  }
  return {
    ...state,
    compactions: dropCommittedCompactions(state.compactions, commits),
    entries,
    live: afterPersisting(state, arrived),
    origins: origins ?? state.origins,
  };
}

/** A live message goes once all its entries are in, including parts already held before this append. */
function afterPersisting(
  state: ChatState,
  arrived: Map<string, number> | undefined,
): readonly LiveMessage[] {
  if (arrived === undefined) {
    return state.live;
  }
  if (state.live.some(({ key }) => key !== null && arrived.has(key) && state.origins.has(key))) {
    for (const { key } of state.entries) {
      const count = key === null ? undefined : arrived.get(key);
      if (key !== null && count !== undefined) {
        arrived.set(key, count + 1);
      }
    }
  }
  return state.live.filter(({ key, message }) => {
    const count = key === null ? undefined : arrived.get(key);
    return count === undefined || count < messageEntries(message).length;
  });
}

/**
 * Whether a page shows the stand-in running row for a compaction it joined after. The status's `isCompacting` lags the
 * stream by a poll, so the stand-in stands only for a page that folded no compaction event: every event that opens a
 * pass bumps `compactionSeq`, so 0 means no live pass (none needs the stand-in), and any pass this page drew — running,
 * or done and awaiting its line — keeps the stale flag from adding a second. A committed line in the transcript read is
 * an older, unrelated pass (a running one writes none), so it never suppresses the stand-in.
 */
export function needsCompactionStandIn(state: ChatState, compacting: boolean): boolean {
  return compacting && state.compactionSeq === 0;
}

/** Drop one oldest done live pass for each newly read compaction line. Other outcomes write no line. */
function dropCommittedCompactions(
  live: readonly LiveCompaction[],
  count: number,
): readonly LiveCompaction[] {
  if (count === 0) {
    return live;
  }
  const first = live.findIndex((pass) => pass.outcome === "done");
  if (first === -1) {
    return live;
  }
  if (count === 1) {
    return live.toSpliced(first, 1);
  }
  let remaining = count;
  return live.filter((pass) => {
    if (pass.outcome === "done" && remaining > 0) {
      remaining -= 1;
      return false;
    }
    return true;
  });
}

function foldAgent(state: ChatState, event: AgentEvent, arrived: number): ChatState {
  switch (event.type) {
    case "agent_start":
      return { ...state, busy: true, prediction: null, startedAt: arrived };
    case "composer_prediction":
      return { ...state, prediction: event.choices };
    case "agent_end":
      // A live message some of whose entries arrived is done: any part the server did not write is dropped, never
      // left as a row with no entry to replace it.
      return {
        ...state,
        busy: false,
        startedAt: null,
        live: state.live.filter((m) => m.key === null || !state.origins.has(m.key)),
      };
    case "queue_update":
      return { ...state, queue: { followUp: event.followUp, steering: event.steering } };
    case "message_update": {
      // A delta cannot apply to a block this stream never saw begin: an update of a message it never saw start is
      // dropped, and that message's end carries it whole.
      const at = state.live.findIndex((m) => m.messageId === event.messageId);
      const live = state.live[at];
      if (live === undefined) {
        return state;
      }
      const message = applyDelta(live.message, event.assistantMessageEvent);
      return { ...state, live: state.live.with(at, { ...live, message }) };
    }
    case "message_start":
    case "message_end": {
      // A start opens (or restarts) the live message, its end replaces it whole; a key already drawn is skipped.
      const at = state.live.findIndex((m) => m.messageId === event.messageId);
      const key = entryKey(event.message);
      if (key !== null && state.origins.has(key)) {
        return at === -1 ? state : { ...state, live: state.live.toSpliced(at, 1) };
      }
      const next: LiveMessage = { key, message: event.message, messageId: event.messageId };
      return { ...state, live: at === -1 ? [...state.live, next] : state.live.with(at, next) };
    }
    case "tool_execution_start":
    case "tool_execution_update":
    case "tool_execution_end":
      return {
        ...state,
        tools: new Map(state.tools).set(
          event.toolCallId,
          toolRun(event, state.tools.get(event.toolCallId)),
        ),
      };
    default: {
      // A compaction pass: its start opens a row that the end closes. Everything else this stream does not fold.
      if (!isCompactionEvent(event)) {
        return state;
      }
      let seq = state.compactionSeq;
      const compactions = foldCompaction(state.compactions, event, arrived, () => {
        seq += 1;
        return seq;
      });
      if (compactions === null) {
        return state;
      }
      return { ...state, compactionSeq: seq, compactions };
    }
  }
}

type ToolEvent = Extract<
  AgentEvent,
  { type: "tool_execution_start" | "tool_execution_update" | "tool_execution_end" }
>;

/**
 * The run as `event` leaves it; `was` is the run before it, whose args an update or end may not repeat. A call that
 * returned stays done: the agent forwards a backgrounded job's later updates on its call (`onDetachedToolUpdate`, its
 * `details.async.state` saying `running`, then `completed`, `failed` or `cancelled`), and only one saying the job
 * stopped changes it.
 */
function toolRun(event: ToolEvent, was: ToolRun | undefined): ToolRun {
  const base = { args: "args" in event ? event.args : was?.args, name: event.toolName };
  switch (event.type) {
    case "tool_execution_start":
      return { ...base, background: false, done: false, images: [], isError: false, result: null };
    case "tool_execution_update": {
      if (was?.done === true) {
        const state = event.partialResult?.details?.async?.state;
        return !was.background || state === undefined || state === "running"
          ? was
          : { ...was, background: false, isError: was.isError || state === "failed" };
      }
      return {
        ...base,
        background: false,
        done: false,
        images: imagesOf(event.partialResult?.content),
        isError: false,
        result: resultText(event.partialResult?.content),
      };
    }
    case "tool_execution_end":
      return {
        ...base,
        background: event.result?.details?.async?.state === "running",
        done: true,
        images: imagesOf(event.result?.content),
        isError: event.isError === true,
        result: resultText(event.result?.content),
      };
  }
}

/** One `assistantMessageEvent` of the agent's `messageUpdates: "delta"` projection, applied to the message so far. */
function applyDelta(message: AgentMessage, update: AgentDelta): AgentMessage {
  if (update.type === "start" || update.type === "done") {
    return update.message ?? message;
  }
  if (update.type === "error") {
    return update.error ?? message;
  }
  const index = update.contentIndex;
  if (index === undefined) {
    return message;
  }
  const content = Array.isArray(message.content) ? [...message.content] : [];
  const block: AgentBlock = content[index] ?? { type: "text" };
  const delta = update.delta ?? "";
  const ended = typeof update.content === "string" ? update.content : "";
  const streamed = typeof block.arguments === "string" ? block.arguments : "";
  const next: Partial<Record<string, AgentBlock>> = {
    image_end: typeof update.content === "object" ? update.content : block,
    text_delta: { ...block, text: (block.text ?? "") + delta },
    text_end: { ...block, ...update.block, text: ended, type: "text" },
    text_start: update.block ?? { text: "", type: "text" },
    thinking_delta: { ...block, thinking: (block.thinking ?? "") + delta },
    thinking_end: { ...block, ...update.block, thinking: ended, type: "thinking" },
    thinking_start: update.block ?? { thinking: "", type: "thinking" },
    // A server block (a web search's call or its result) arrives whole once it ended.
    server_block_end: update.block ?? block,
    // The arguments as the JSON text streamed so far; the tool line names the tool until it parses.
    toolcall_delta: { ...block, arguments: streamed + delta },
    toolcall_end: update.toolCall ?? block,
    toolcall_start: update.block ?? { arguments: "", type: "toolCall" },
  };
  const replaced = next[update.type];
  if (replaced === undefined) {
    return message;
  }
  content[index] = replaced;
  return { ...message, content };
}

/** The entries every live message draws as, in the order they stream, each with the id of its message. */
export function liveEntries(state: ChatState): { messageId: string; entry: TranscriptEntry }[] {
  return state.live.flatMap((m) =>
    messageEntries(m.message).map((entry) => ({ entry, messageId: m.messageId })),
  );
}

// The mapping below is `crates/overlord/src/api/transcript.rs`'s, so a live message is drawn as its persisted entry will be.

/** Characters a tool line keeps: enough to tell which command or file. */
const TOOL_CUT = 200;
/** Characters a tool result keeps. */
const RESULT_CUT = 20_000;
/** The argument that says what a tool call was about, first match wins. */
const SUBJECT_ARGS = ["command", "path", "pattern", "url", "query"] as const;
/** A server tool's call in an assistant message (Anthropic's `server_tool_use`), drawn as a tool line. */
const SERVER_TOOL_USE = "server_tool_use";
/** What the provider's web search answered (`web_search_tool_result`), drawn as its call's result. */
const WEB_SEARCH_RESULT = "web_search_tool_result";
/** The web search tool's name. */
const WEB_SEARCH = "web_search";

const zArgs = z.record(z.string(), z.unknown());
/** The injected message the agent turns `/skill:<name> <args>` into, and what it keeps of what was typed. */
const SKILL_PROMPT = "skill-prompt";
const zSkillDetails = z.looseObject({
  args: z.string().optional(),
  name: z.string().optional(),
  prompt: z.string().optional(),
});
/** The injected message another agent's IRC message is, and its words and sender. Mirrors `api/transcript.rs`. */
const IRC_INCOMING = "irc:incoming";
const zIrcDetails = z.looseObject({
  from: z.string().optional(),
  fromLabel: z.string().optional(),
  message: z.string().optional(),
});

/** The agent's identity of a message: `<role>:<timestamp>`, plus `:<toolCallId>` for a tool result. */
function entryKey(message: AgentMessage): string | null {
  if (message.timestamp === undefined) {
    return null;
  }
  return message.role === "toolResult" && message.toolCallId !== undefined
    ? `${message.role}:${message.timestamp}:${message.toolCallId}`
    : `${message.role}:${message.timestamp}`;
}

/** A message's text blocks joined by a line break, or its content when it is a plain string. */
function texts(content: AgentMessage["content"]): string {
  if (typeof content === "string") {
    return content;
  }
  return (content ?? [])
    .flatMap((b) => (b.type === "text" && b.text !== undefined && b.text !== "" ? [b.text] : []))
    .join("\n");
}

/** A tool call's arguments, stored as an object or as JSON text (complete or still streaming); null unparsed. */
function argsOf(value: unknown): Record<string, unknown> | null {
  if (typeof value !== "string") {
    return zArgs.safeParse(value).data ?? null;
  }
  try {
    return zArgs.safeParse(JSON.parse(value)).data ?? null;
  } catch {
    return null;
  }
}

/** `bash: bun test`, `read: src/a.ts`: the tool `name` and the first line of what it was given (`args`). */
function toolLine(name: string, args: Record<string, unknown> | null): string | null {
  if (name === "") {
    return null;
  }
  const about = SUBJECT_ARGS.map((key) => args?.[key]).find(
    (v): v is string => typeof v === "string" && v.trim() !== "",
  );
  const first = about?.trim().split("\n")[0]?.trim() ?? "";
  const text = first === "" ? name : `${name}: ${first}`;
  return text.length <= TOOL_CUT ? text : `${text.slice(0, TOOL_CUT - 1)}…`;
}

/** A tool result's text, cut at `RESULT_CUT` with the full length said; null when it has no content. */
function resultText(content: AgentMessage["content"]): string | null {
  return content === undefined ? null : cutResult(texts(content));
}

/** `text` cut at `RESULT_CUT` with the full length said. */
function cutResult(text: string): string {
  return text.length <= RESULT_CUT ? text : `${text.slice(0, RESULT_CUT)}… (${text.length} chars)`;
}

/** A string field of `fields`, else "". */
function stringOf(fields: Record<string, unknown> | undefined, key: string): string {
  const value = fields?.[key];
  return typeof value === "string" ? value : "";
}

/**
 * A web search's result as the call's result: `[1] <title>` and its URL indented below, one per page found; or a
 * failed one saying its `error_code`.
 */
function searchResult(block: AgentBlock, base: Base): TranscriptEntry {
  const found = block["content"];
  const pages = Array.isArray(found)
    ? found.flatMap((page) => {
        const fields = zArgs.safeParse(page).data;
        return fields === undefined ? [] : [fields];
      })
    : null;
  const text =
    pages === null
      ? stringOf(zArgs.safeParse(found).data, "error_code")
      : pages
          .map((page, at) => `[${at + 1}] ${stringOf(page, "title")}\n    ${stringOf(page, "url")}`)
          .join("\n");
  return {
    ...base,
    call: { id: stringOf(block, "tool_use_id"), name: WEB_SEARCH },
    error: pages === null,
    role: "result",
    text: cutResult(text),
  };
}

/**
 * An assistant's words: its text blocks joined by a line break, but when one carries citations, the texts in a row (a
 * cited answer arrives as consecutive fragments of one paragraph) joined as they are.
 */
function assistantText(content: AgentMessage["content"]): string {
  if (!Array.isArray(content)) {
    return texts(content);
  }
  const cited = content.some((b) => {
    const citations = b["citations"];
    return b.type === "text" && Array.isArray(citations) && citations.length > 0;
  });
  let out = "";
  // Whether a text of the current run of text blocks was said.
  let inRun = false;
  for (const b of content) {
    if (b.type !== "text") {
      inRun = false;
    } else if (b.text !== undefined && b.text !== "") {
      out += out !== "" && !(cited && inRun) ? `\n${b.text}` : b.text;
      inRun = true;
    }
  }
  return out;
}

/**
 * The pictures a message or result carries inline. A `blob:` ref (the agent's stored form, should one reach a live frame)
 * names bytes this side cannot read: it is left out, and the persisted entry, read back by overlordd, brings it.
 */
function imagesOf(content: AgentMessage["content"]): Images {
  return (Array.isArray(content) ? content : []).flatMap((b) =>
    b.type === "image" &&
    b.data !== undefined &&
    !b.data.startsWith("blob:") &&
    b.mimeType !== undefined
      ? [{ data: b.data, mimeType: b.mimeType }]
      : [],
  );
}

/**
 * The form an `ask` call shows; null for any other block, one whose form the tool refused, or one whose arguments
 * are still streaming (it draws as a tool line until they are whole).
 */
function askOf(block: AgentBlock): string | null {
  if (block.type !== "toolCall" || block.name !== ASK) {
    return null;
  }
  const html = argsOf(block.arguments)?.["html"];
  return typeof html === "string" && formProblem(html) === null ? html.trim() : null;
}

/** The card a `ticket_card` call shows; null for any other block, a refused one, or one still streaming. */
function ticketCardOf(block: AgentBlock): Card | null {
  return block.type === "toolCall" && block.name === TICKET_CARD
    ? cardOf(argsOf(block.arguments))
    : null;
}

/**
 * The chat lens a `lens_set` call shows; null for any other block (a `question` call included: it lives in the Questions
 * panel), a dashboard lens, a refused one, or one still streaming.
 */
function chatLensOfBlock(block: AgentBlock) {
  if (block.type !== "toolCall" || block.name === undefined) {
    return null;
  }
  return LENS_SET_TOOLS.has(block.name) ? chatLensOf(argsOf(block.arguments)) : null;
}

type Base = Pick<TranscriptEntry, "at" | "id" | "key" | "ts">;

/** A call the chat draws as its own entry, an ask, a chat lens or a ticket card, in place of its tool line; null otherwise. */
function shownOf(block: AgentBlock, base: Base): TranscriptEntry | null {
  const call = { id: block.id ?? "" };
  const html = askOf(block);
  if (html !== null) {
    return { ...base, call: { ...call, name: ASK }, role: "ask", text: html };
  }
  const lens = chatLensOfBlock(block);
  if (lens !== null) {
    return {
      ...base,
      call: { ...call, name: block.name ?? "" },
      lens: { id: lens.id, title: lens.title },
      role: "lens",
      text: lens.title,
    };
  }
  const card = ticketCardOf(block);
  return card === null
    ? null
    : {
        ...base,
        call: { ...call, name: TICKET_CARD },
        card: { kind: card.kind, slugs: [...card.slugs] },
        role: "card",
        text: cardLine(card),
      };
}

/** A tool result's entry; none for a shown ask's, lens's or card's, which its entry replaces, or one that names no call. */
function resultEntries(m: AgentMessage, base: Base): TranscriptEntry[] {
  // A shown ask's, lens's or card's result says nothing the user needs: its entry replaces it. A refused one stays, as a failed call.
  if (
    (m.toolName === ASK ||
      m.toolName === TICKET_CARD ||
      (m.toolName !== undefined &&
        (LENS_SET_TOOLS.has(m.toolName) || QUESTION_TOOLS.has(m.toolName)))) &&
    m.isError !== true
  ) {
    return [];
  }
  const images = imagesOf(m.content);
  return m.toolCallId === undefined
    ? []
    : [
        {
          ...base,
          call: { id: m.toolCallId, name: m.toolName ?? "" },
          error: m.isError === true,
          role: "result",
          text: resultText(m.content) ?? "",
          ...(images.length > 0 ? { images } : {}),
        },
      ];
}

/**
 * What the agent shows of an injected message: the user's `/skill:<name> <args>` as the words they typed, never the skill's
 * text the agent sends in their place; another agent's IRC message as its words and sender; any other as a notice
 * (overlordd streams a harness's only when it shows).
 */
function customEntries(m: AgentMessage, base: Base): TranscriptEntry[] {
  if (m.display !== true) {
    return [];
  }
  const said =
    m.customType === IRC_INCOMING
      ? ircEntry(m, base)
      : m.customType === SKILL_PROMPT
        ? skillEntry(m, base)
        : null;
  if (said !== null) {
    return [said];
  }
  const notice = typeof m.content === "string" ? m.content.trim() : "";
  return notice === "" ? [] : [{ ...base, role: "notice", text: notice }];
}

/**
 * Another agent's message (overlordd's notices included): its words and who sent them, never the agent's wrapper; null
 * when its details hold no words, which fall through to a notice of its text.
 */
function ircEntry(m: AgentMessage, base: Base): TranscriptEntry | null {
  const irc = zIrcDetails.safeParse(m.details).data;
  const message = irc?.message?.trim();
  if (message === undefined) {
    return null;
  }
  const from = irc?.fromLabel ?? `agent ${irc?.from ?? "?"}`;
  return { ...base, from, role: "irc", text: message };
}

/**
 * The user's `/skill:<name>` invocation as the words they typed, the `/skill:<name>` where they put it (omp's
 * `details.prompt`), with the skill's name. Mirrors `skill_entry` in `session_files/transcript.rs`.
 */
function skillEntry(m: AgentMessage, base: Base): TranscriptEntry {
  const typed = zSkillDetails.safeParse(m.details).data;
  const skill = typed?.name?.trim();
  return {
    ...base,
    role: "user",
    text: typedText(typed?.prompt, skill, typed?.args),
    ...(skill === undefined ? {} : { skill }),
  };
}

/**
 * What the user typed for a skill: omp's `prompt` (the whole message, the skill in its place), else, from an omp that
 * records only the skill and the words around it, `/skill:<name>` leading them.
 */
function typedText(
  prompt: string | undefined,
  skill: string | undefined,
  args: string | undefined,
): string {
  const typed = prompt?.trim();
  if (typed !== undefined && typed !== "") {
    return typed;
  }
  const words = (args ?? "").trim();
  if (skill === undefined) {
    return words;
  }
  return words === "" ? `/skill:${skill}` : `/skill:${skill} ${words}`;
}

/** The tool line of a block: a call other than a shown one, or a server tool's call; null for any other. */
function lineOf(b: AgentBlock, shown: TranscriptEntry | null | undefined): string | null {
  if (b.type === "toolCall" && shown === null) {
    return toolLine(b.name ?? "", argsOf(b.arguments));
  }
  return b.type === SERVER_TOOL_USE ? toolLine(b.name ?? "", argsOf(b["input"])) : null;
}

/** The tool lines of an assistant message: a call other than a shown one, a server tool's call and web search result. */
function toolEntries(
  blocks: readonly AgentBlock[],
  shown: readonly (TranscriptEntry | null)[],
  base: Base,
) {
  const out: TranscriptEntry[] = [];
  blocks.forEach((b, i) => {
    if (b.type === WEB_SEARCH_RESULT) {
      out.push(searchResult(b, base));
      return;
    }
    const line = lineOf(b, shown[i]);
    if (line !== null) {
      const sent = b.type === "toolCall" ? ircSentOf(b.name ?? "", argsOf(b.arguments)) : null;
      out.push({
        ...base,
        call: { id: b.id ?? "", name: b.name ?? "" },
        role: "tool",
        ...(sent === null ? {} : "pid" in sent ? { sent } : { sent_named: sent }),
        text: line,
      });
    }
  });
  return out;
}

/** An assistant's thinking, one entry for each of its blocks that holds any. */
function thinkingEntries(blocks: readonly AgentBlock[], base: Base): TranscriptEntry[] {
  return blocks.flatMap((b) => {
    const thinking = b.type === "thinking" ? (b.thinking ?? "").trim() : "";
    return thinking === "" ? [] : [{ ...base, role: "thinking" as const, text: thinking }];
  });
}

/** What follows an assistant's words: its asks and cards, its tool lines, and a notice when its turn stopped early. */
function afterWords(m: AgentMessage, blocks: readonly AgentBlock[], base: Base): TranscriptEntry[] {
  const shown = blocks.map((b) => shownOf(b, base));
  const out = [...shown.filter((e) => e !== null), ...toolEntries(blocks, shown, base)];
  // A turn that stopped early says so, as the agent's own UI does.
  if (m.stopReason === "aborted" || m.stopReason === "error") {
    const why = (m.errorMessage ?? "").trim();
    out.push({ ...base, role: "notice", text: why === "" ? m.stopReason : why });
  }
  return out;
}

/** A user's or an assistant's words and pictures: none when it has neither. */
function wordsOf(
  m: AgentMessage & { role: "user" | "assistant" },
  blocks: readonly AgentBlock[],
  base: Base,
): TranscriptEntry[] {
  const text = (m.role === "assistant" ? assistantText(m.content) : texts(m.content)).trim();
  const sent = m.role === "user" && blocks.some((b) => b.type === "image");
  const images = sent ? imagesOf(m.content) : [];
  if (text === "" && !sent) {
    return [];
  }
  return [
    {
      ...base,
      role: m.role,
      text,
      ...(images.length > 0 ? { images } : {}),
      ...(m.role === "user" && m.steering === true ? { steering: true } : {}),
    },
  ];
}

/** A user's or an assistant's message: its words and pictures, and for an assistant its thinking, asks, cards and calls. */
function chatEntries(
  m: AgentMessage & { role: "user" | "assistant" },
  base: Base,
): TranscriptEntry[] {
  const blocks = Array.isArray(m.content) ? m.content : [];
  const words = wordsOf(m, blocks, base);
  return m.role === "assistant"
    ? [...thinkingEntries(blocks, base), ...words, ...afterWords(m, blocks, base)]
    : words;
}

/**
 * The entries one agent message draws as: a user's words and pictures, and a skill they invoked as the words they typed;
 * an assistant's thinking, words, asks, ticket cards and other tool lines; a result and its pictures, except a
 * shown ask's or ticket card's; an injected message the agent shows as a notice. Mirrors
 * `crates/overlord/src/api/transcript.rs`.
 */
export function messageEntries(m: AgentMessage): TranscriptEntry[] {
  const base: Base = { at: m.timestamp ?? null, id: null, key: entryKey(m), ts: null };
  switch (m.role) {
    case "toolResult":
      return resultEntries(m, base);
    case "custom":
      return customEntries(m, base);
    case "user":
    case "assistant":
      return chatEntries({ ...m, role: m.role }, base);
    default:
      return [];
  }
}
