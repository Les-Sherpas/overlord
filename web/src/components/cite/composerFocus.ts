import type { CiteSink } from "@overlord/core/chat/cite";

/** Send, or Steer while a turn runs: the composer's one primary button (`ComposerButtons`). */
const SEND = "button[data-composer-send]:not(:disabled)";
const BOX = 'textarea[role="combobox"][aria-label="Message"]';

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

/** `cite`, then the focus to the composer's box: whatever was just cited is written about there. */
export function focusingCite(cite: CiteSink): CiteSink {
  return (citation, queueKey) => {
    cite(citation, queueKey);
    window.setTimeout(() => focusComposer(), 0);
  };
}
