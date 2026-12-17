import { useMemo } from "react";
import { revisedCards } from "./answers";
import { type ChatState, drawnRows, groupRows, liveEntries, turnsOf } from "./fold";

/**
 * What the conversation draws from the folded chat `state`: its turns, the display-only cards a newer one of the same
 * id replaced, and the messages still streaming. Each is memoised on what it reads: a streamed token redraws the live
 * row only.
 */
export function useTranscriptModel(state: ChatState) {
  const rows = useMemo(() => drawnRows(state), [state]);
  // A message written since the stream joined is still live until a reload reads it back: read both.
  const revised = useMemo(
    () => revisedCards([...state.entries, ...liveEntries(state).map((l) => l.entry)]),
    [state],
  );
  const shown = useMemo(
    () => groupRows(rows, state.busy, state.startedAt),
    [rows, state.busy, state.startedAt],
  );
  const turns = useMemo(() => turnsOf(shown), [shown]);
  // The keys of the messages still streaming, one string so a token that adds none keeps the set.
  const streamingKeys = useMemo(
    () =>
      liveEntries(state)
        .flatMap((l) => (l.entry.key == null ? [] : [l.entry.key]))
        .join("\n"),
    [state],
  );
  const streaming = useMemo(() => new Set(streamingKeys.split("\n")), [streamingKeys]);
  return { revised, streaming, turns };
}
