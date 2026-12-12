import { type Chip, chipLabel } from "./chips";
import type { Suggestion } from "./suggestion";

/** What choosing a completion does to the box's text: `insert` replaces `[start, end)`, and a `chip` is what it then names. */
type CompletionEdit = {
  readonly start: number;
  readonly end: number;
  readonly insert: string;
  readonly chip?: Chip;
};

/**
 * The edit that choosing `item` makes: the word under the caret, from where it starts (`start`, the `/`, `@` or `$`
 * that opened the completions) through its end, is replaced by the item's insert, or becomes its chip and a space to
 * type on.
 */
export function completionEdit(
  item: Suggestion,
  start: number,
  caret: number,
  text: string,
): CompletionEdit {
  // The word under the caret, through its end, and one space after it when the insert brings its own.
  const word = caret + (/^\S*/u.exec(text.slice(caret))?.[0].length ?? 0);
  if (item.chip === undefined) {
    const end = item.insert.endsWith(" ") && text[word] === " " ? word + 1 : word;
    return { end, insert: item.insert, start };
  }
  // The word becomes the chip, and a space to type on.
  return {
    chip: item.chip,
    end: text[word] === " " ? word + 1 : word,
    insert: `${chipLabel(item.chip)} `,
    start,
  };
}
