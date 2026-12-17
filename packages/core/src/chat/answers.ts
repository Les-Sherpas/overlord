/**
 * The user's answers to the main session's asks and cards, read from the conversation itself: overlordd sends each to
 * the main session as a message opening with `[ask <call id>]` (`crates/overlord/src/store/asks.rs` `tool_answer_text`,
 * `card_answer_text`): their answers line by line, then the form data; a card's click and note; or a dismissal. The
 * questions themselves are answered in the head's Questions list, never in the chat; the chat draws the answer as the
 * user's message, in their words (`answerWords`).
 */
import type { TranscriptEntry } from "@overlord/api/events";

type Answer =
  | { readonly kind: "answered"; readonly lines: readonly string[] }
  | { readonly kind: "dismissed"; readonly card: string | null };

/** An answer message's opening: the ask's call id, then what follows it. */
const MARKER = /^\[ask (\S+)\] /u;

/** The call id a message to the main session answers, or null when it answers no ask. */
export function answeredCall(text: string): string | null {
  return MARKER.exec(text)?.[1] ?? null;
}

/** A card's click, as `card_answer_text` writes it: `Card "<title>": the user chose "<label>" (<action id>).`, then a note. */
const CARD_CLICK =
  /^Card "(.*)": the user chose "(.*)" \([a-z0-9-]+\)\.(?:\nTheir note: ([\s\S]*))?$/u;

/** One answer message read: the answer lines above its data, or a dismissal. */
function answerOf(text: string): Answer {
  const body = text.replace(MARKER, "");
  const dismissed = /^[^\n]*dismissed your (?:ask|card "(.*)")/u.exec(body);
  if (dismissed !== null) {
    return { card: dismissed[1] ?? null, kind: "dismissed" };
  }
  const click = CARD_CLICK.exec(body);
  if (click !== null) {
    const [, title = "", label = "", note] = click;
    return {
      kind: "answered",
      lines: [`${title}: chose "${label}"`, ...(note ? [`Note: ${note}`] : [])],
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

/**
 * The display-only cards a later card of the same id revises, by call id: overlordd keeps only the newest one, so an
 * earlier one says it was replaced.
 */
export function revisedCards(entries: readonly TranscriptEntry[]): ReadonlySet<string> {
  const revised = new Set<string>();
  const cardCalls = new Map<string, string>();
  for (const entry of entries) {
    if (entry.role === "card" && entry.call != null && entry.action_card != null) {
      const earlier = cardCalls.get(entry.action_card.id);
      if (earlier !== undefined) {
        revised.add(earlier);
      }
      cardCalls.set(entry.action_card.id, entry.call.id);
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
    return answer.card === null
      ? "Dismissed your ask without answering it."
      : `Dismissed your card "${answer.card}" without choosing.`;
  }
  return ["Answered your ask:", ...answer.lines.map((line) => `- ${line}`)].join("\n");
}
