/**
 * A ticket's status as the Tasks table's chip says it: one of a fixed set, derived only from overlordd's facts (the row's
 * status from the session's turn and pane, and `Subject.waiting`: its card, its ask, its merge slot, its checks), never
 * from the watcher. Beside the chip, the condition that ends the wait when one is known: a card's close condition
 * (`clearsLabel`), the script a probe runs, or the ticket it waits behind.
 */

import type { BlockerJson, WaitingOn } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { byHandLabel, clearsLabel } from "../blockers/blockers";
import { word } from "../vocab";
import type { SubjectRow } from "./rows";

/** Every status the chip says, in the order the column sorts them: what needs the eye first. */
export const TASK_STATUSES = [
  "stuck",
  "you",
  "guard",
  "checks-red",
  "changes",
  "idle",
  "working",
  "checks",
  "review",
  "merge",
  "task",
  "condition",
  "parked",
  "not-started",
  "done",
] as const;
export type TaskStatusKey = (typeof TASK_STATUSES)[number];

/** A chip's colour, one of the panel's Badge variants. */
export type TaskStatusTone =
  | "info"
  | "accent"
  | "purple"
  | "ok"
  | "warn"
  | "destructive"
  | "outline"
  | "secondary";

/** What ends the wait: its words, the sentence its tooltip adds, and the ticket it waits behind (a link). */
export type TaskCondition = {
  readonly text: string;
  readonly hint: string | null;
  readonly ticket: string | null;
};

export type TaskStatus = {
  readonly key: TaskStatusKey;
  readonly condition: TaskCondition | null;
  /** overlordd's sentence for the wait (`WaitingOn.detail`), for the chip's tooltip; null when nothing waits. */
  readonly detail: string | null;
};

export const TASK_STATUS_TONE: Readonly<Record<TaskStatusKey, TaskStatusTone>> = {
  changes: "purple",
  checks: "accent",
  "checks-red": "destructive",
  condition: "accent",
  done: "secondary",
  guard: "warn",
  idle: "warn",
  merge: "accent",
  "not-started": "outline",
  parked: "outline",
  review: "purple",
  stuck: "destructive",
  task: "outline",
  working: "ok",
  you: "warn",
};

/** The chip's own word: short, so it fits the column beside its icon and colour; `taskStatusWord` says it in full. */
export function taskStatusShort(key: TaskStatusKey, vocab: Vocab): string {
  switch (key) {
    case "checks":
      return "Checks";
    case "checks-red":
      return "Failing";
    case "review":
      return "Review";
    case "changes":
      return "Changes";
    case "merge":
      return "Merge";
    case "you":
      return "You";
    case "guard":
      return "Guard";
    case "not-started":
      return "Queued";
    case "task":
      return word(vocab, "ticket", { sentence: true });
    default:
      return taskStatusWord(key, vocab);
  }
}

/** The status in full: the chip's tooltip and accessible name, the filter's value. */
export function taskStatusWord(key: TaskStatusKey, vocab: Vocab): string {
  switch (key) {
    case "working":
      return "Working";
    case "checks":
      return "Waiting on checks";
    case "checks-red":
      return "Checks failing";
    case "review":
      return "Waiting on review";
    case "changes":
      return "Changes requested";
    case "merge":
      return "Waiting on merge";
    case "you":
      return "Waiting on you";
    case "guard":
      return "Blocked by guard";
    case "parked":
      return "Parked";
    case "condition":
      return "Waiting";
    case "task":
      return `Waiting on ${word(vocab, "ticket")}`;
    case "stuck":
      return "Stuck";
    case "not-started":
      return "Not started";
    case "idle":
      return "Idle";
    case "done":
      return "Done";
    default:
      return key satisfies never;
  }
}

/** A key from a filter's or a sort's raw value; null for anything else. */
export function taskStatusKey(v: unknown): TaskStatusKey | null {
  return TASK_STATUSES.find((k) => k === v) ?? null;
}

/** The status a wait card says, by its kind and, for a named wait, by what clears it. */
function cardKey(card: BlockerJson): TaskStatusKey {
  switch (card.kind) {
    case "rule":
      return "guard";
    case "parked":
      return "parked";
    case "broken-infra":
    case "broken-agent":
      return "stuck";
    default:
      break;
  }
  switch (card.clears.kind) {
    case "checks":
    case "trunk-checks":
    case "run":
      return "checks";
    case "review":
    case "pool-review":
      return "review";
    case "merged":
    case "outside-pr":
      return "merge";
    case "task":
      return "task";
    default:
      return "condition";
  }
}

/**
 * A card's close condition: a probe's script by name with its description as the hint, a catalog condition in words
 * (`#306 merges`), else, for a card only a hand clears, what its session wrote it waits for, with who clears it as the
 * hint.
 */
function cardCondition(card: BlockerJson, vocab: Vocab): TaskCondition | null {
  if (card.clears.kind === "probe") {
    const name = card.probe?.name ?? card.clears.ref;
    return name === null
      ? null
      : { hint: card.probe?.description ?? null, text: name, ticket: null };
  }
  const label = clearsLabel(card.clears, vocab);
  if (label !== null) {
    return {
      hint: null,
      text: label,
      ticket: card.clears.kind === "task" ? card.clears.ref : null,
    };
  }
  const prose = card.prose.trim();
  return prose === "" ? null : { hint: byHandLabel(card.clears), text: prose, ticket: null };
}

/** The ticket a wait names, as its condition: "<ticket> closes". */
function ticketCondition(slug: string, vocab: Vocab): TaskCondition {
  return { hint: null, text: `${word(vocab, "ticket")} ${slug} closes`, ticket: slug };
}

/** The status of a ticket nobody works now, from what overlordd says it waits on. */
function waitingKey(waiting: WaitingOn): TaskStatusKey {
  switch (waiting.kind) {
    case "unassigned":
    case "starting":
    case "queued":
      return "not-started";
    case "session_gone":
      return "stuck";
    case "ask":
    case "merge_awaits_user":
      return "you";
    case "dep":
      return "task";
    case "blocker":
      return waiting.card === undefined ? "condition" : cardKey(waiting.card);
    case "ci_failing":
      return "checks-red";
    case "ci_running":
      return "checks";
    case "review_changes":
      return "changes";
    case "review_waiting":
    case "in_review":
      return "review";
    case "merge_preparing":
    case "merge_call":
    case "merge_called":
    case "merge_expired":
    case "base_busy":
      return "merge";
    case "unknown":
      return "idle";
    default:
      return waiting.kind satisfies never;
  }
}

function waitingCondition(waiting: WaitingOn, vocab: Vocab): TaskCondition | null {
  if (waiting.card !== undefined) {
    return cardCondition(waiting.card, vocab);
  }
  return waiting.ticket === undefined ? null : ticketCondition(waiting.ticket, vocab);
}

/** The sentence a stopped session's chip says on hover. */
const STOPPED = "Its session's agent is down: it needs a restart.";

/** What overlordd says a row waits on while nobody works it; null while it is done, down or in a turn. */
function waitOf(row: SubjectRow): WaitingOn | null {
  return row.status === "done" || row.status === "stopped" || row.status === "working"
    ? null
    : (row.subject.waiting ?? null);
}

/**
 * A row's status key: done once closed, stuck while its session's agent is down, working while its session is in a turn
 * on it, else what it waits on (`Subject.waiting`), idle when overlordd sent no fact.
 */
export function taskStatusKeyOf(row: SubjectRow): TaskStatusKey {
  switch (row.status) {
    case "done":
      return "done";
    case "stopped":
      return "stuck";
    case "working":
      return "working";
    default: {
      const waiting = waitOf(row);
      return waiting === null ? "idle" : waitingKey(waiting);
    }
  }
}

/** A row's status with the condition that ends its wait and overlordd's sentence for it. */
export function taskStatusOf(row: SubjectRow, vocab: Vocab): TaskStatus {
  const waiting = waitOf(row);
  return {
    condition: waiting === null ? null : waitingCondition(waiting, vocab),
    detail: row.status === "stopped" ? STOPPED : (waiting?.detail ?? null),
    key: taskStatusKeyOf(row),
  };
}

/** The tint a row flashes in when its status just changed to `key`: a fault red, a call on the owner amber. */
export function statusFlash(key: TaskStatusKey): "ok" | "warn" | "destructive" | "outline" {
  switch (TASK_STATUS_TONE[key]) {
    case "destructive":
      return "destructive";
    case "warn":
      return "warn";
    case "ok":
      return "ok";
    default:
      return "outline";
  }
}
