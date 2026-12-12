import type { TranscriptEntry } from "@overlord/api/events";
import { useCallback, useMemo } from "react";
import type { PendingAsk } from "../asks/reply";
import { onCard, outcomesOf } from "./answers";
import { type ChatState, drawnRows, groupRows, liveEntries, turnsOf } from "./fold";

/**
 * What the conversation draws from the folded chat `state` and the `asks` overlordd keeps for the user: its turns, the
 * outcome of each ask, the ask a card takes the answer of (by the call it came from), the messages still streaming,
 * and which entries are not drawn (the user's answers, which an ask's card shows instead). Each is memoised on what it
 * reads: a streamed token redraws the live row only.
 */
export function useTranscriptModel(state: ChatState, asks: readonly PendingAsk[]) {
  const rows = useMemo(() => drawnRows(state), [state]);
  // A message written since the stream joined is still live until a reload reads it back: read both.
  const outcomes = useMemo(
    () => outcomesOf([...state.entries, ...liveEntries(state).map((l) => l.entry)]),
    [state],
  );
  const pendingByCall = useMemo(
    () => new Map(asks.flatMap((a) => (a.call == null ? [] : [[a.call, a] as const]))),
    [asks],
  );
  const shown = useMemo(
    () => groupRows(rows, state.busy, state.startedAt),
    [rows, state.busy, state.startedAt],
  );
  const turns = useMemo(() => turnsOf(shown), [shown]);
  /** The user's answers an ask's card shows instead: the conversation draws nothing for them. */
  const hidden = useCallback((entry: TranscriptEntry) => onCard(entry, outcomes), [outcomes]);
  // The keys of the messages still streaming, one string so a token that adds none keeps the set.
  const streamingKeys = useMemo(
    () =>
      liveEntries(state)
        .flatMap((l) => (l.entry.key == null ? [] : [l.entry.key]))
        .join("\n"),
    [state],
  );
  const streaming = useMemo(() => new Set(streamingKeys.split("\n")), [streamingKeys]);
  return { hidden, outcomes, pendingByCall, streaming, turns };
}
