import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import { useContext } from "react";
import { useNow } from "../now";

/** How long the change stream stays down, while the page keeps reopening it, before overlordd counts as silent. */
export const DOWN_AFTER_MS = 30_000;

/** Since when overlordd has gone unanswered, once that counts as not answering. */
export type Silence = { readonly since: number };

/**
 * Whether overlordd stopped answering: the shell's change stream (`useChangeStream`) has been down `DOWN_AFTER_MS` —
 * dropped, refused or silent, and not opened again. A tab in the background closes its stream and starts afresh when
 * shown, so its time away never counts. `null` while overlordd answers.
 */
export function useNotAnswering(): Silence | null {
  const { lostSince } = useContext(StreamStateContext);
  const now = useNow();
  if (lostSince === null || now - lostSince < DOWN_AFTER_MS) {
    return null;
  }
  return { since: lostSince };
}
