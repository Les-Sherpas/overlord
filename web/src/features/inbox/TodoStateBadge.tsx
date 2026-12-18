import type { Vocab } from "@overlord/api/vocab";
import { stateWord } from "@overlord/core/vocab";
import { StateTag } from "@/components/molecules/StateTag";

/** A todo's state as a badge: an ask in the info tone, an error in the destructive one, the rest plain. */
export function TodoStateBadge({
  state,
  vocab,
}: {
  readonly state: string;
  readonly vocab: Vocab;
}) {
  let tone: "info" | "destructive" | "outline" = "outline";
  if (state === "ask") {
    tone = "info";
  } else if (state === "error") {
    tone = "destructive";
  }
  // A state is a bracketed tag, like a terminal's status column: `[in progress]`. The brackets are drawn, never read.
  return <StateTag look="bracket" tone={tone} word={stateWord(vocab, "todo", state)} />;
}
