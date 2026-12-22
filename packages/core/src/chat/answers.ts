/**
 * The user's answers to the main session's asks and questions, read from the conversation itself: overlordd sends each to
 * the main session as a message opening with `[ask <call id>]` (`crates/overlord/src/store/asks.rs` `tool_answer_text`,
 * `card_answer_text`, `answer_text` in `lenses/questions.rs`): their answers line by line, then the data; or a dismissal.
 * An ask's form is answered in the head's Questions list; a question in the chat or there. The chat draws the answer
 * as the user's message, in their words (`answerWords`).
 */
import type { TranscriptEntry } from "@overlord/api/events";

type Answer =
  | {
      readonly kind: "answered";
      readonly lines: readonly string[];
      readonly question: string | null;
    }
  | {
      readonly kind: "dismissed";
      readonly card: string | null;
      readonly question: string | null;
    };

/** An answer message's opening: the ask's call id, then what follows it. */
const MARKER = /^\[ask (\S+)\] /u;

/** The call id a message to the main session answers, or null when it answers no ask. */
export function answeredCall(text: string): string | null {
  return MARKER.exec(text)?.[1] ?? null;
}

/** A card's click, as `card_answer_text` writes it: `Card "<title>": the user chose "<label>" (<action id>).`, then a note. */
const CARD_CLICK =
  /^Card "(.*)": the user chose "(.*)" \([a-z0-9-]+\)\.(?:\nTheir note: ([\s\S]*))?$/u;

/** A question's answer opens `the user answered "<title>":` (`answer_text` in `crates/overlord/src/lenses/questions.rs`). */
const ASKED = /^the user answered "(.*)":/u;

/** Only a dismissal's own opening, never words inside a question or card title. */
const DISMISSED =
  /^[Tt]he user dismissed your (?:ask without answering it\.|card "(.*)" without choosing\.|question "(.*)" without answering it\.)/u;

/** One answer message read: the answer lines above its data, or a dismissal. */
function answerOf(text: string): Answer {
  const body = text.replace(MARKER, "");
  const dismissed = DISMISSED.exec(body);
  if (dismissed !== null) {
    return { card: dismissed[1] ?? null, kind: "dismissed", question: dismissed[2] ?? null };
  }
  const click = CARD_CLICK.exec(body);
  if (click !== null) {
    const [, title = "", label = "", note] = click;
    return {
      kind: "answered",
      lines: [`${title}: chose "${label}"`, ...(note ? [`Note: ${note}`] : [])],
      question: null,
    };
  }
  const [words = ""] = body.split("\n```json");
  const lines = words
    .split("\n")
    .slice(1)
    .map((line) => line.replace(/^- /u, "").trim())
    .filter((line) => line !== "");
  return { kind: "answered", lines, question: ASKED.exec(body)?.[1] ?? null };
}

/**
 * The chat lenses a later one of the same lens id revises, by call id: overlordd keeps one lens per id (and one open ask
 * for its buttons), so an earlier entry says it was replaced.
 */
export function revisedLenses(entries: readonly TranscriptEntry[]): ReadonlySet<string> {
  const revised = new Set<string>();
  const lensCalls = new Map<string, string>();
  for (const entry of entries) {
    if (entry.role === "lens" && entry.call != null && entry.lens != null) {
      const earlier = lensCalls.get(entry.lens.id);
      if (earlier !== undefined) {
        revised.add(earlier);
      }
      lensCalls.set(entry.lens.id, entry.call.id);
    }
  }
  return revised;
}

/** An answer message in the user's words, without its marker and form data: what its bubble says. */
export function answerWords(text: string): string | null {
  if (answeredCall(text) === null) {
    return null;
  }
  const answer = answerOf(text);
  if (answer.kind === "dismissed") {
    if (answer.question !== null) {
      return `Dismissed your question "${answer.question}" without answering it.`;
    }
    return answer.card === null
      ? "Dismissed your ask without answering it."
      : `Dismissed your card "${answer.card}" without choosing.`;
  }
  const head = answer.question === null ? "Answered your ask:" : `Answered "${answer.question}":`;
  return [head, ...answer.lines.map((line) => `- ${line}`)].join("\n");
}
