/**
 * How each of the main session's asks and cards ended, read from the conversation itself, so a reload shows the same:
 * overlordd sends the user's answer to the main session as a message opening with `[ask <call id>]`
 * (`crates/overlord/src/store/asks.rs` `tool_answer_text`, `card_answer_text`): their answers line by line, then the form
 * data; a card's click and note; or a dismissal.
 */
import type { TranscriptEntry } from "@overlord/api/events";
import type { PendingAsk } from "../asks/reply";
import { chatText } from "./chat.i18n";

export type Answer =
  | { readonly kind: "answered"; readonly lines: readonly string[] }
  | { readonly kind: "dismissed" };

/** An answer message's opening: the ask's call id, then what follows it. */
const MARKER = /^\[ask (\S+)\] /u;

/** The call id a message to the main session answers, or null when it answers no ask. */
export function answeredCall(text: string): string | null {
  return MARKER.exec(text)?.[1] ?? null;
}

/** A card's click, as `card_answer_text` writes it: `Card "<title>": the user chose "<label>" (<action id>).`, then a note. */
const CARD_CLICK =
  /^Card ".*": the user chose "(.*)" \([a-z0-9-]+\)\.(?:\nTheir note: ([\s\S]*))?$/u;

/** One answer message read: the answer lines above its data, or a dismissal. */
function answerOf(text: string): Answer {
  const body = text.replace(MARKER, "");
  if (/^[^\n]*dismissed your (?:ask|card)/u.test(body)) {
    return { kind: "dismissed" };
  }
  const click = CARD_CLICK.exec(body);
  if (click !== null) {
    const [, label = "", note] = click;
    return {
      kind: "answered",
      lines: [chatText("chose", { label }), ...(note ? [chatText("answerNote", { note })] : [])],
    };
  }
  const [words = ""] = body.split("\n```json");
  const lines = words
    .split("\n")
    .slice(1)
    .map((line) => line.replace(/^- /u, "").trim())
    .filter((line) => line !== "");
  return { kind: "answered", lines };
}

/** What the conversation says of its asks. */
export type AskOutcomes = {
  /** The answer to each answered ask, by call id; the first message answering it wins. */
  readonly answers: ReadonlyMap<string, Answer>;
  /** The asks some later message of the user's follows: one still unanswered with no row waiting is closed, not opening. */
  readonly followed: ReadonlySet<string>;
  /**
   * The asks a later ask follows: overlordd keeps one open ask per session, its newest, so one of these still unanswered
   * with no row waiting was superseded by it.
   */
  readonly superseded: ReadonlySet<string>;
  /** Every ask and card with buttons drawn, by call id: an answer to one of them is its card's to show. */
  readonly asked: ReadonlySet<string>;
  /** The cards a later card of the same id revises: overlordd keeps only the newest one open. */
  readonly revised: ReadonlySet<string>;
};

/** Every ask's outcome in `entries`. */
export function outcomesOf(entries: readonly TranscriptEntry[]): AskOutcomes {
  const answers = new Map<string, Answer>();
  const followed = new Set<string>();
  const superseded = new Set<string>();
  const open: string[] = [];
  const asked = new Set<string>();
  const revised = new Set<string>();
  const cardCalls = new Map<string, string>();
  let newest: string | null = null;
  for (const entry of entries) {
    if (entry.role === "ask" && entry.call !== undefined && entry.call !== null) {
      if (newest !== null && newest !== entry.call.id) {
        superseded.add(newest);
      }
      newest = entry.call.id;
      open.push(entry.call.id);
      asked.add(entry.call.id);
    } else if (entry.role === "card" && entry.call != null && entry.action_card != null) {
      // A card with buttons waits for its click as an ask does, but another ask never supersedes it; only a card of its
      // own id does, and it is then the newer one that stays open.
      const earlier = cardCalls.get(entry.action_card.id);
      if (earlier !== undefined) {
        revised.add(earlier);
      }
      cardCalls.set(entry.action_card.id, entry.call.id);
      if (entry.action_card.actions.length > 0) {
        open.push(entry.call.id);
        asked.add(entry.call.id);
      }
    } else if (entry.role === "user") {
      for (const id of open) {
        followed.add(id);
      }
      open.length = 0;
      const call = answeredCall(entry.text);
      if (call !== null && !answers.has(call)) {
        answers.set(call, answerOf(entry.text));
      }
    }
  }
  return { answers, asked, followed, revised, superseded };
}

/**
 * The asks of a session that its conversation draws no card for: a child's blocking form has no `call`, and an ask whose call
 * the transcript does not hold (yet, or any more) has no row to answer in. These wait on the owner with nowhere to be
 * answered but a surface of their own.
 */
export function unplacedAsks<A extends PendingAsk>(
  asks: readonly A[],
  entries: readonly TranscriptEntry[],
): readonly A[] {
  if (asks.length === 0) {
    return asks;
  }
  const { asked } = outcomesOf(entries);
  return asks.filter((a) => a.call == null || !asked.has(a.call));
}

/**
 * Whether `entry` is an answer its ask's card shows in its place: one the user sent between turns, whose ask is drawn. One
 * steered into a running turn is drawn where the session took it in, among the turn's calls.
 */
export function onCard(entry: TranscriptEntry, outcomes: AskOutcomes): boolean {
  return (
    entry.role === "user" &&
    entry.steering !== true &&
    outcomes.asked.has(answeredCall(entry.text) ?? "")
  );
}

/** An answer message in the user's words, without its marker and form data: what a steered answer's bubble says. */
export function answerWords(text: string): string | null {
  if (answeredCall(text) === null) {
    return null;
  }
  const answer = answerOf(text);
  return answer.kind === "dismissed"
    ? chatText("dismissedAsk")
    : [chatText("answeredAsk"), ...answer.lines.map((line) => `- ${line}`)].join("\n");
}
