import type { ChatState } from "./fold";
import { drawnRows } from "./fold";

/**
 * What the running turn is doing now, for the composer's target line: the transcript's last row while it is a tool
 * call still running (`bash: overlord merge status`) or a thought being written. Null while the turn has said nothing
 * yet (it waits on the model's first token), which the line reads as "thinking".
 */
export function runningActivity(state: ChatState | null): string | null {
  if (state === null || !state.busy) {
    return null;
  }
  const last = drawnRows(state).at(-1);
  if (last === undefined) {
    return null;
  }
  if (last.kind === "call") {
    return last.ended === null ? last.line : null;
  }
  return last.kind === "thinking" ? "thinking" : null;
}
