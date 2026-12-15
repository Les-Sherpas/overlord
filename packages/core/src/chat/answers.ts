/**
 * How each of the main session's asks ended, read from the conversation itself, so a reload shows the same: overlordd sends
 * The user's answer to the main session as a message opening with `[ask <call id>]` (`crates/overlord/src/store/asks.rs`
 * `tool_answer_text`): their answers line by line, then the form data; or a dismissal.
 */
import type { TranscriptEntry } from "@overlord/api/events";
import type { PendingAsk } from "../asks/reply";

export type Answer =
  | { readonly kind: "answered"; readonly lines: readonly string[] }
  | { readonly kind: "dismissed" };

/** An answer message's opening: the ask's call id, then what follows it. */
const MARKER = /^\[ask (\S+)\] /u;

/** The call id a message to the main session answers, or null when it answers no ask. */
export function answeredCall(text: string): string | null {
  return MARKER.exec(text)?.[1] ?? null;
}

/** One answer message read: the answer lines above its data, or a dismissal. */
function answerOf(text: string): Answer {
  const body = text.replace(MARKER, "");
  if (/^[^\n]*dismissed your ask/u.test(body)) {
    return { kind: "dismissed" };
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
  /** Every ask drawn, by call id: an answer to one of them is its card's to show. */
  readonly asked: ReadonlySet<string>;
};

/** Every ask's outcome in `entries`. */
export function outcomesOf(entries: readonly TranscriptEntry[]): AskOutcomes {
  const answers = new Map<string, Answer>();
  const followed = new Set<string>();
  const superseded = new Set<string>();
  const open: string[] = [];
  const asked = new Set<string>();
  let newest: string | null = null;
  for (const entry of entries) {
    if (entry.role === "ask" && entry.call !== undefined && entry.call !== null) {
      if (newest !== null && newest !== entry.call.id) {
        superseded.add(newest);
      }
      newest = entry.call.id;
      open.push(entry.call.id);
      asked.add(entry.call.id);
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
  return { answers, asked, followed, superseded };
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
    ? "Dismissed your ask without answering it."
    : ["Answered your ask:", ...answer.lines.map((line) => `- ${line}`)].join("\n");
}
