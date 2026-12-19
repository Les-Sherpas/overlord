import { useMemo } from "react";
import { revisedLenses } from "./answers";
import { type ChatState, drawnRows, groupRows, liveEntries, turnsOf } from "./fold";
import { type StoredChatLens, withUnanchoredLenses } from "./lens-unanchored";

/**
 * What the conversation draws from the folded chat `state` and the chat's stored `lenses` (oldest first): its turns, the
 * chat lenses a newer one of the same id replaced, and the messages still streaming. A stored lens no `lens_set` call
 * anchors is drawn where it was first set (`withUnanchoredLenses`); `whole` says the conversation's start is held. Each
 * is memoised on what it reads: a streamed token redraws the live row only.
 */
export function useTranscriptModel(
  folded: ChatState,
  lenses: readonly StoredChatLens[],
  whole: boolean,
) {
  const state = useMemo(() => {
    if (lenses.length === 0) {
      return folded;
    }
    const entries = withUnanchoredLenses(
      folded.entries,
      [...folded.entries, ...liveEntries(folded).map((l) => l.entry)],
      lenses,
      whole,
    );
    return entries === folded.entries ? folded : { ...folded, entries };
  }, [folded, lenses, whole]);
  const rows = useMemo(() => drawnRows(state), [state]);
  // A message written since the stream joined is still live until a reload reads it back: read both.
  const revised = useMemo(
    () => revisedLenses([...state.entries, ...liveEntries(state).map((l) => l.entry)]),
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
