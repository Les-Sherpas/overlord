/**
 * How a raw text becomes the words a notification may show: the title and body are plain words that fit one and two
 * lines; anything technical (overlordd's raw reason, a status, a stack, a command) goes behind Details.
 */

/** The longest reason that is still a sentence: about two lines at the pop-up's width. */
export const BODY_CHARS = 140;

const TECHNICAL = /(?:\b[45]\d\d\b|[{}<>]|\n|\bat \S+:\d+)/u;

/** `reason` as a body when it reads as words, else as the details; nothing for an empty one. */
export function reasonParts(reason: string): { readonly body?: string; readonly details?: string } {
  const text = reason.trim();
  if (text === "") {
    return {};
  }
  return text.length <= BODY_CHARS && !TECHNICAL.test(text) ? { body: text } : { details: text };
}

/** How far into a label its colon may stand for the part before it to be a title. */
const TITLE_CHARS = 40;

/**
 * A panel action's done label as a title and a body: "Marked done: <the whole todo>" is the title "Marked done" over
 * the todo; "3 of 5 put back; 2 refused (…): …" is the first clause over the rest. A label with neither stays a title.
 */
export function titleAndBody(label: string): { readonly title: string; readonly body?: string } {
  const at = label.search(/[:;] /u);
  return at > 0 && at <= TITLE_CHARS
    ? { body: label.slice(at + 2), title: label.slice(0, at) }
    : { title: label };
}

/** `text` as its first sentence and the rest: the title and the body of a message written as two short sentences. */
export function firstSentence(text: string): { readonly title: string; readonly body?: string } {
  const at = text.search(/[.!?] /u);
  return at === -1
    ? { title: text }
    : { body: text.slice(at + 2).trim(), title: text.slice(0, at + 1) };
}
