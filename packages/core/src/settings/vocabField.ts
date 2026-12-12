import { type ControlProps, useField } from "./control";
import { termText, termWords } from "./rows";

/**
 * A term's state as its two words, one and several, rather than the stored `one|many`, started again from the stored
 * words when they change. `submit`: both emptied give the default back, an emptied plural is stored as the word alone,
 * an emptied word with a plural is refused (`unsavable`).
 */
export function useVocabField({
  row,
  write,
  reset,
}: Pick<ControlProps, "row" | "write" | "reset">) {
  const stored = row.value ?? "";
  const start = termWords(stored);
  const [words, setWords] = useField(stored, 0, start);
  const { one, many } = words;
  const text = termText(one, many);
  const dirty = text !== termText(start.one, start.many);
  const blank = one.trim() === "";
  return {
    blank,
    dirty,
    many,
    one,
    revert: () => setWords(start),
    setMany: (next: string) => setWords({ many: next, one }),
    setOne: (next: string) => setWords({ many, one: next }),
    submit: () => {
      if (!dirty) {
        return;
      }
      if (blank && many.trim() === "") {
        reset?.();
      } else if (!blank) {
        write(text);
      }
    },
    unsavable: blank && many.trim() !== "",
  };
}
