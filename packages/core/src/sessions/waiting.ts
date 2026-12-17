/**
 * What an open ticket waits on (`Subject.waiting`, derived by overlordd from the stores that own each fact): said under
 * its status while nobody works it (open, between turns, stalled, stopped), with its sentence on hover and the ticket it waits
 * behind linked. One the server explains nothing of reads "Waiting on: unknown" in the warning colour: a stale ticket
 * must not look fine.
 */

import type { WaitingOn } from "@overlord/api/client/types.gen";
import { saidText } from "../i18n/said";
import { LINE_JOIN, plainLine } from "../markdown/plainLine";
import type { SubjectRow } from "./rows";
import type { StatusKey } from "./status";
import { waitingText } from "./waiting.i18n";

/** Whether a status's pill reads that nobody works the ticket now: those say what it waits on. */
const WAITS: Readonly<Record<StatusKey, boolean>> = {
  between: true,
  done: false,
  open: true,
  stalled: true,
  stopped: true,
  working: false,
};

/** No sentence of overlordd's: a fact the panel words itself reads as its own text. */
const UNSAID = { params: {}, parts: {}, template: "" };

/** The few words of a waiting fact, in the panel's language. */
export function waitingWords(w: WaitingOn): string {
  return saidText(w.said.text, w.text);
}

/** The sentence of a waiting fact, in the panel's language. */
export function waitingSentence(w: WaitingOn): string {
  return saidText(w.said.detail, w.detail);
}

/** What a ticket's row says it waits on: none while it is worked or done. */
export function waitingOf(r: SubjectRow): WaitingOn | null {
  if (!WAITS[r.status]) {
    return null;
  }
  return (
    r.subject.waiting ?? {
      detail: waitingText("unknownDetail"),
      kind: "unknown",
      said: { detail: UNSAID, text: UNSAID },
      text: waitingText("unknownText"),
    }
  );
}

/**
 * The fact on one line: its words, then the title of the note it quotes (a pin asking the user), its own plain text. The
 * body is never folded in: a row reads the title, and only a full view draws the Markdown body.
 */
export function waitingLine(w: WaitingOn): string {
  const title = w.note === undefined ? "" : plainLine(w.note);
  return title === "" ? waitingWords(w) : `${waitingWords(w)}${LINE_JOIN}${title}`;
}
