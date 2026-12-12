/** Setting text as parts: what the daemon writes between backticks is code, the rest is prose. */
export type Span = { readonly code: boolean; readonly text: string };

/** A backtick pair holding something on one line; a lone backtick stays prose. */
const TICKED = /`([^`\n]+)`/gu;

/** `text` as prose and code spans, in order; the backticks themselves are dropped. */
export function spans(text: string): readonly Span[] {
  const parts: Span[] = [];
  let at = 0;
  for (const m of text.matchAll(TICKED)) {
    if (m.index > at) {
      parts.push({ code: false, text: text.slice(at, m.index) });
    }
    parts.push({ code: true, text: m[1] ?? "" });
    at = m.index + m[0].length;
  }
  if (at < text.length) {
    parts.push({ code: false, text: text.slice(at) });
  }
  return parts;
}

/** A note shorter than this is read whole, even on a phone. */
const FOLD_OVER = 120;

/** Words whose full stop ends no sentence. */
const ABBREVIATION = /\b(?:e\.g|i\.e|etc|vs)\.$/iu;

/**
 * A long note as its first sentence and the rest, for a screen with no room for both: a sentence ends at `.`, `!` or `?`
 * followed by a space, outside backticks. A short note, or one sentence, has no rest.
 */
export function foldNote(text: string): { readonly head: string; readonly rest: string } {
  if (text.length <= FOLD_OVER) {
    return { head: text, rest: "" };
  }
  let ticked = false;
  for (let i = 0; i < text.length; i += 1) {
    const c = text.charAt(i);
    if (c === "`") {
      ticked = !ticked;
    } else if (!ticked && ".!?".includes(c) && /\s/u.test(text.charAt(i + 1))) {
      const head = text.slice(0, i + 1);
      if (!ABBREVIATION.test(head)) {
        return { head, rest: text.slice(i + 1).trim() };
      }
    }
  }
  return { head: text, rest: "" };
}
