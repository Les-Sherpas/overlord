import { useEffect, useRef } from "react";
import { isSendChord, pageOwns, singleKey } from "@/lib/keys";

/** What a key press asks of the frame. */
export type ReaderKeyAction =
  | "back"
  | "blur"
  | "close"
  | "filter"
  | "next"
  | "open"
  | "previous"
  | "send";

/** Where the frame's keys stay out: a field, where they type. */
const FIELD = 'input, textarea, select, [contenteditable]:not([contenteditable="false"])';
/** A booldeck's cards own ← → ↓ and Esc. */
const BOOLDECK = "[data-booldeck]";
/** An Enter on one of these activates it; it never opens the cursor row. */
const ACTIVATES = "button, a, summary, [role=button]";

function within(target: EventTarget | null, selector: string): boolean {
  return target instanceof Element && target.closest(selector) !== null;
}

/**
 * What `event` asks of the frame (keyboard map: ↑↓ or J/K, ↵, Esc or ←, ⌘↵/Ctrl↵, `/`), or null when it is not the
 * frame's: while focus is in a field the frame acts on nothing but Esc (which blurs it) and the send chord, and in a
 * `[data-booldeck]` on nothing at all. J, K and `/` obey the one-character shortcuts switch; no key acts while a dialog
 * or menu holds the page.
 */
export function keyActionOf(event: KeyboardEvent, inReader: boolean): ReaderKeyAction | null {
  if (event.isComposing || within(event.target, BOOLDECK)) {
    return null;
  }
  if (isSendChord(event)) {
    return inReader && !event.defaultPrevented ? "send" : null;
  }
  if (event.metaKey || event.ctrlKey || event.altKey || !pageOwns(event)) {
    return null;
  }
  const field = within(event.target, FIELD);
  if (event.key === "Escape") {
    if (field) {
      return "blur";
    }
    return inReader ? "back" : "close";
  }
  if (field) {
    return null;
  }
  return navigationKey(event, inReader);
}

/** The keys that move, go back, filter or open, once the field, booldeck, chord and Escape cases are out of the way. */
function navigationKey(event: KeyboardEvent, inReader: boolean): ReaderKeyAction | null {
  const letters = singleKey(event);
  const lower = event.key.toLowerCase();
  if (event.key === "ArrowDown" || (letters && lower === "j")) {
    return "next";
  }
  if (event.key === "ArrowUp" || (letters && lower === "k")) {
    return "previous";
  }
  if (inReader) {
    return event.key === "ArrowLeft" ? "back" : null;
  }
  if (event.key === "/" && letters) {
    return "filter";
  }
  return event.key === "Enter" && !within(event.target, ACTIVATES) ? "open" : null;
}

/**
 * Listens on the document while the frame is mounted (so Esc works before focus has entered it) and runs the handler of
 * `keyActionOf`'s answer, after `preventDefault`. `handlers` may change every render; the listener is bound once.
 * `repeating` is true while the key that last acted is held down (a cross-fade is skipped then).
 */
export function useReaderKeys(
  inReader: boolean,
  handlers: Readonly<Record<ReaderKeyAction, () => void>>,
  repeating: { current: boolean },
): void {
  const latest = useRef({ handlers, inReader });
  latest.current = { handlers, inReader };
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const action = keyActionOf(event, latest.current.inReader);
      if (action === null) {
        return;
      }
      repeating.current = event.repeat;
      event.preventDefault();
      latest.current.handlers[action]();
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [repeating]);
}
