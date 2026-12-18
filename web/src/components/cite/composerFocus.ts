import type { CiteSink } from "@overlord/core/chat/cite";

/** Send, or Steer while a turn runs: the composer's one primary button (`ComposerButtons`). */
const SEND = "button[data-composer-send]:not(:disabled)";
const BOX = 'textarea[role="combobox"][aria-label="Message"]';
/** A composer citation's own note field (`Cited`). */
const NOTE = '[data-slot="cite-note"]';

/**
 * Moves the focus to the composer's Send, which never sends by itself; to its box while Send cannot send (nothing typed
 * or cited yet). An artifact's `window.lavish.sendQueuedPrompts()` asks for this (spec §4).
 */
export function focusSend(root: ParentNode = document): void {
  (root.querySelector<HTMLElement>(SEND) ?? root.querySelector<HTMLElement>(BOX))?.focus();
}

/** Moves the focus to the composer's box, where what was just cited is written about. */
export function focusComposer(root: ParentNode = document): void {
  root.querySelector<HTMLElement>(BOX)?.focus();
}

/**
 * `cite`, then the focus to where what was just cited is written about: the note of the citation it added, else (no note
 * added, as for a duplicate) the composer's box.
 */
export function focusingCite(cite: CiteSink): CiteSink {
  return (citation, queueKey) => {
    const before = new Set(document.querySelectorAll(NOTE));
    cite(citation, queueKey);
    window.setTimeout(() => {
      const added = Array.from(document.querySelectorAll<HTMLElement>(NOTE)).find(
        (note) => !before.has(note),
      );
      if (added === undefined) {
        focusComposer();
      } else {
        added.focus();
      }
    }, 0);
  };
}
