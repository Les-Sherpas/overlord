import type { PinView } from "@overlord/api/client/types.gen";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { useCallback, useState, useSyncExternalStore } from "react";
import { isFresh } from "./noteView";

/** The notes the user opened or closed by hand, by `noteExpansionKey`; kept for the life of the page, which is the session. */
const chosen = new Map<string, boolean>();
const listeners = new Set<() => void>();

/** Where a note's state is kept: its id and the instant it was pinned, so another workspace's note of the same id stays apart. */
export function noteExpansionKey(pin: Pick<PinView, "id" | "created">): string {
  return `${pin.id}@${pin.created ?? ""}`;
}

/** A CRITICAL note, or one just added, opens with the list; every other note starts collapsed. */
export function startsExpanded(pin: Pick<PinView, "level" | "created">, now: number): boolean {
  return pin.level === "CRITICAL" || isFresh(pin, now);
}

/** A paragraph or title as compared: plain text, closing punctuation and surrounding blanks dropped. */
function sameWords(markdown: string): string {
  return plainLine(markdown).replace(/[\s.!?:;,…]+$/u, "");
}

/** A note's body as shown: its Markdown, minus a first paragraph that only repeats the title. */
export function noteBody(pin: Pick<PinView, "title" | "text">): string {
  const body = pin.text.trim();
  const [first = "", ...rest] = body.split(/\n\s*\n/u);
  const title = sameWords(pin.title);
  return title !== "" && sameWords(first) === title ? rest.join("\n\n").trim() : body;
}

/** Whether a note has anything to open: a body, a command or a link. */
export function hasDetails(pin: Pick<PinView, "title" | "text" | "cmd" | "links">): boolean {
  return noteBody(pin) !== "" || pin.cmd !== null || pin.links.length > 0;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * A note's expanded state, as the user last set it, else as it started when first drawn (`startsExpanded`, judged once,
 * so a note does not fold on its own as it ages); and the setter that keeps the choice.
 */
export function useNoteExpanded(
  pin: Pick<PinView, "id" | "created" | "level">,
  now: number,
): readonly [expanded: boolean, setExpanded: (next: boolean) => void] {
  const key = noteExpansionKey(pin);
  const [fallback] = useState(() => startsExpanded(pin, now));
  const expanded = useSyncExternalStore(subscribe, () => chosen.get(key) ?? fallback);
  const setExpanded = useCallback(
    (next: boolean) => {
      chosen.set(key, next);
      for (const listener of listeners) {
        listener();
      }
    },
    [key],
  );
  return [expanded, setExpanded];
}

/** Forgets every choice: a test's clean slate. */
export function resetNoteExpansion(): void {
  chosen.clear();
}
