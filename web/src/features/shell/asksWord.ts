import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";

/** "1 ask", "3 asks": the count of the main session's open asks. */
export function asksWord(count: number): string {
  return `${count} ${word(NO_VOCAB, "ask", { count })}`;
}
