import type { AgentEvent, TranscriptEntry } from "@overlord/api/events";

/**
 * A compaction pass as the chat draws it, from omp's live event pair and from the session file's `compaction` line.
 * omp reports no percentage and no phase stream: a running pass shows the state, the elapsed time and the context
 * gauge, never a progress bar. Everything here comes from what omp emits (see `docs/rpc.md` in the omp tree).
 */

/** How a pass ended: running, or the four the events and the line report. */
export type CompactionOutcome = "running" | "done" | "aborted" | "skipped" | "failed";

/** A compaction pass the stream saw: running, or ended before its persisted line arrived. */
export type LiveCompaction = {
  /** Stable across the pass: `compaction:<n>`, and the key of the row it draws. */
  readonly key: string;
  /** When its start event arrived, by the page's clock (epoch ms); null when this page never saw the start (it joined
   * mid-pass), so no elapsed time is shown (elapsed from page-open would be false). */
  readonly startedAt: number | null;
  /** When its end event arrived; null while it runs. */
  readonly endedAt: number | null;
  /** The method that ran, normalized (`soft`, `remote`, `snapcompact`, `handoff`, `shake`). */
  readonly method: string | null;
  /** Why it ran: `threshold`, `overflow`, `idle`, `incomplete`, or `manual`. */
  readonly reason: string | null;
  /** The `/compact <mode>` subcommand, when one was given. */
  readonly mode: string | null;
  /** Context tokens before the pass, as the event result reports them. */
  readonly tokensBefore: number | null;
  readonly outcome: CompactionOutcome;
  readonly error: string | null;
  /** The summary a committed live pass left (`result.summary`); null while it runs or when its end carried none. */
  readonly summary: string | null;
  readonly willRetry: boolean;
};

/** The four event types omp emits around a compaction pass. */
const COMPACTION_EVENTS = [
  "auto_compaction_start",
  "auto_compaction_end",
  "manual_compaction_start",
  "manual_compaction_end",
] as const;

export type CompactionEvent = Extract<
  AgentEvent,
  {
    type:
      | "auto_compaction_start"
      | "auto_compaction_end"
      | "manual_compaction_start"
      | "manual_compaction_end";
  }
>;

export function isCompactionEvent(event: AgentEvent): event is CompactionEvent {
  return (COMPACTION_EVENTS as readonly string[]).includes(event.type);
}

/**
 * omp's auto action as the method that ran: `context-full` is the portable LLM summary, which the session line and
 * the agent's own divider call `soft`. Every other action already names its method.
 */
export function methodOfAction(action: string | null | undefined): string | null {
  if (action === null || action === undefined || action === "") {
    return null;
  }
  return action === "context-full" ? "soft" : action;
}

/** Why an automatic pass ran, in the user's terms; `manual` is a `/compact`. Unknown values pass through. */
export function reasonLabel(reason: string | null): string | null {
  switch (reason) {
    case null:
      return null;
    case "threshold":
      return "context nearly full";
    case "overflow":
      return "context overflowed";
    case "idle":
      return "idle";
    case "incomplete":
      return "the response was cut off";
    case "manual":
      return "asked for";
    default:
      return reason;
  }
}

/** The method, in the user's terms. */
export function methodLabel(method: string | null): string {
  switch (method) {
    case "soft":
      return "Summarised";
    case "remote":
      return "Compacted by the provider";
    case "snapcompact":
      return "Snap-compacted";
    case "handoff":
      return "Handed off";
    case "shake":
      return "Shaken";
    case null:
      return "Compacted";
    default:
      return method;
  }
}

/** `12,345`: a token count as the chat reads it. */
export function tokens(n: number): string {
  return n.toLocaleString("en-US");
}

/** What a pass's outcome reads as. */
export function outcomeLabel(outcome: CompactionOutcome): string {
  switch (outcome) {
    case "running":
      return "running";
    case "done":
      return "done";
    case "aborted":
      return "cancelled";
    case "skipped":
      return "skipped";
    case "failed":
      return "failed";
  }
}

/**
 * The rows one compaction event leaves the live list as, or null when the event is not one. A start opens a pass
 * (replacing a pass with no end already, so a missed end never strands a row); an end closes the newest open one. An
 * end with no start (a stream joined mid-pass) still closes with a row of its own.
 */
export function foldCompaction(
  live: readonly LiveCompaction[],
  event: CompactionEvent,
  at: number,
  next: () => number,
): readonly LiveCompaction[] | null {
  switch (event.type) {
    case "auto_compaction_start":
      return [
        ...live.filter((c) => c.outcome !== "running"),
        {
          endedAt: null,
          error: null,
          key: `compaction:${next()}`,
          method: methodOfAction(event.action),
          mode: null,
          outcome: "running",
          reason: event.reason,
          startedAt: at,
          summary: null,
          tokensBefore: null,
          willRetry: false,
        },
      ];
    case "manual_compaction_start":
      return [
        ...live.filter((c) => c.outcome !== "running"),
        {
          endedAt: null,
          error: null,
          key: `compaction:${next()}`,
          method: null,
          mode: event.mode ?? null,
          outcome: "running",
          reason: "manual",
          startedAt: at,
          summary: null,
          tokensBefore: null,
          willRetry: false,
        },
      ];
    case "auto_compaction_end":
      return close(live, at, next, {
        aborted: event.aborted,
        errorMessage: event.errorMessage,
        method: methodOfAction(event.action),
        result: event.result,
        reason: null,
        skipped: event.skipped,
        summary: event.result?.summary,
        willRetry: event.willRetry,
      });
    case "manual_compaction_end":
      return close(live, at, next, {
        aborted: event.aborted,
        errorMessage: event.errorMessage,
        method: null,
        result: event.result,
        reason: null,
        skipped: event.skipped,
        summary: event.result?.summary,
        willRetry: false,
      });
  }
}

/** The outcome an end event reports: skipped, cancelled, failed, else done. */
function outcomeOf(end: {
  aborted: boolean;
  errorMessage: string | undefined;
  skipped: boolean | undefined;
}): CompactionOutcome {
  if (end.skipped === true) {
    return "skipped";
  }
  if (end.aborted) {
    return "aborted";
  }
  return end.errorMessage === undefined || end.errorMessage === "" ? "done" : "failed";
}

/** The open pass of `live`, or a fresh one when the stream joined mid-pass. */
function open(live: readonly LiveCompaction[]): LiveCompaction | undefined {
  for (let i = live.length - 1; i >= 0; i -= 1) {
    const pass = live[i];
    if (pass !== undefined && pass.outcome === "running") {
      return pass;
    }
  }
  return undefined;
}

function close(
  live: readonly LiveCompaction[],
  at: number,
  next: () => number,
  end: {
    aborted: boolean;
    errorMessage: string | undefined;
    method: string | null;
    result: { tokensBefore?: number | undefined; summary?: string | undefined } | undefined;
    reason: string | null;
    skipped: boolean | undefined;
    summary: string | undefined;
    willRetry: boolean;
  },
): readonly LiveCompaction[] {
  const outcome = outcomeOf(end);
  const error = end.errorMessage === undefined || end.errorMessage === "" ? null : end.errorMessage;
  const before = end.result?.tokensBefore ?? null;
  const summary = end.summary === undefined || end.summary === "" ? null : end.summary;
  const prior = open(live);
  const closed: LiveCompaction = {
    endedAt: at,
    error,
    key: prior?.key ?? `compaction:${next()}`,
    method: end.method ?? prior?.method ?? null,
    mode: prior?.mode ?? null,
    outcome,
    reason: prior?.reason ?? end.reason,
    startedAt: prior?.startedAt ?? null,
    summary: summary ?? prior?.summary ?? null,
    tokensBefore: before ?? prior?.tokensBefore ?? null,
    willRetry: end.willRetry,
  };
  const withoutPrior = prior === undefined ? live : live.filter((c) => c.key !== prior.key);
  return [...withoutPrior, closed];
}

/**
 * A live pass as the chat entry it draws as: a `compaction` role, so the conversation's row machinery places it like
 * any other entry. Its `compaction` carries what the events knew; the persisted line, when it lands, replaces it whole
 * (the fold drops the live pass when the entry arrives).
 *
 * The wire's `outcome` is the four terminal ones only: a running pass omits it, which is how the row reads `running`
 * (`Compaction.tsx`).
 */
export function liveEntry(live: LiveCompaction): TranscriptEntry {
  return {
    at: live.startedAt,
    compaction: {
      method: live.method ?? undefined,
      reason: live.reason ?? undefined,
      mode: live.mode ?? undefined,
      tokens_before: live.tokensBefore ?? undefined,
      ...(live.outcome === "running" ? {} : { outcome: live.outcome }),
      ...(live.error === null ? {} : { error: live.error }),
      ...(live.summary === null ? {} : { summary: live.summary }),
      ...(live.willRetry ? { will_retry: true } : {}),
    },
    id: live.key,
    key: null,
    role: "compaction",
    text: "",
    ts: live.startedAt === null ? null : new Date(live.startedAt).toISOString(),
  };
}

/**
 * A running pass the stream never announced: a page that opened (or reloaded) during one sees no
 * `auto_compaction_start`, only the status's `isCompacting`. Its method and reason are unknown, and so is its start,
 * so the row shows the running state and the context pressure, and no elapsed time.
 */
export function assumedRunning(key: string): LiveCompaction {
  return {
    endedAt: null,
    error: null,
    key,
    method: null,
    mode: null,
    outcome: "running",
    reason: null,
    startedAt: null,
    summary: null,
    tokensBefore: null,
    willRetry: false,
  };
}
