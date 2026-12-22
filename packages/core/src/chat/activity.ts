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
  const rows = drawnRows(state);
  // Only live passes are appended out of order. A committed, persisted line still ends the preceding activity.
  const passesAt = rows.length - state.compactions.length;
  const last = rows.findLast(
    (row, index) =>
      index < passesAt || row.kind !== "message" || row.entry.compaction?.outcome === undefined,
  );
  if (last === undefined) {
    return null;
  }
  if (last.kind === "call") {
    return last.ended === null ? last.line : null;
  }
  return last.kind === "thinking" ? "thinking" : null;
}
