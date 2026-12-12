import { useSyncExternalStore } from "react";

/** A request to show a cited part of an artifact: `seq` tells one request from the next, so the same part can be shown again. */
export type Reveal = { readonly id: string; readonly selector: string; readonly seq: number };

let current: Reveal | null = null;
const listeners = new Set<() => void>();

function publish(next: Reveal | null): void {
  current = next;
  for (const listener of listeners) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** How long a request waits for a page to show it: a panel that has no page by then (failed, archived) never will. */
export const REVEAL_WAIT_MS = 15_000;

let last = 0;

/**
 * Asks artifact `id`'s page to show `selector`. The chat that holds a chip and the dock that holds the panel share no
 * ancestor of ours, so the request waits here until the panel's frame has loaded and takes it (`consumeReveal`), or
 * until `REVEAL_WAIT_MS` has passed, so a part never shows by a chip pressed long before.
 */
export function revealArtifact(id: string, selector: string): void {
  last += 1;
  const seq = last;
  publish({ id, selector, seq });
  setTimeout(() => consumeReveal(seq), REVEAL_WAIT_MS);
}

/** Takes request `seq` off once it was shown, so reopening the artifact later does not show it again. */
export function consumeReveal(seq: number): void {
  if (current?.seq === seq) {
    publish(null);
  }
}

/** The request waiting for artifact `id`; null for none, or for another artifact's. */
export function useReveal(id: string): Reveal | null {
  const waiting = useSyncExternalStore(subscribe, () => current);
  return waiting?.id === id ? waiting : null;
}
