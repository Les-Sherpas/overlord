import { type KeyboardEventHandler, type RefObject, useCallback, useEffect, useRef } from "react";
import { isSendChord, singleKey } from "@/lib/keys";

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
const OVERLAY = '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]';
const UNAVAILABLE = '[hidden], [inert], [aria-hidden="true"], .hidden';
const DOCK_SHEET = '[role="dialog"][data-dock]';

function within(target: EventTarget | null, selector: string): boolean {
  return target instanceof Element && target.closest(selector) !== null;
}

/**
 * What `event` asks of the frame (keyboard map: ↑↓ or J/K, ↵, Esc or ←, ⌘↵/Ctrl↵, `/`), or null when it is not the
 * frame's: fields own ordinary keys except Esc (which blurs them), and a booldeck owns its arrow keys. J, K and `/`
 * obey the one-character shortcuts switch.
 */
function keyActionOf(event: KeyboardEvent, inReader: boolean): ReaderKeyAction | null {
  if (event.isComposing || event.defaultPrevented) {
    return null;
  }
  if (isSendChord(event)) {
    return inReader && !event.repeat ? "send" : null;
  }
  if (event.metaKey || event.ctrlKey || event.altKey || within(event.target, BOOLDECK)) {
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

/** A reader can use its own dock sheet, but not a menu or dialog in front of it. */
function ownsKeys(frame: HTMLElement, target: EventTarget | null): boolean {
  if (frame.closest(UNAVAILABLE) !== null || within(target, UNAVAILABLE)) {
    return false;
  }
  const sheet = frame.closest(DOCK_SHEET);
  const targetOverlay = target instanceof Element ? target.closest(OVERLAY) : null;
  if (targetOverlay !== null && targetOverlay !== sheet) {
    return false;
  }
  for (const overlay of frame.ownerDocument.querySelectorAll(OVERLAY)) {
    if (
      overlay !== sheet &&
      !overlay.hasAttribute("data-closed") &&
      overlay.closest(UNAVAILABLE) === null
    ) {
      return false;
    }
  }
  return true;
}

/**
 * Handles keys in the frame before the dock sheet can dismiss itself on Escape. The document listener still permits
 * navigation before focus has entered the frame, but a send must originate inside it.
 */
export function useReaderKeys(
  frameRef: RefObject<HTMLElement | null>,
  inReader: boolean,
  handlers: Readonly<Record<ReaderKeyAction, () => void>>,
  repeating: RefObject<boolean>,
): KeyboardEventHandler<HTMLElement> {
  const latest = useRef({ handlers, inReader });
  latest.current = { handlers, inReader };
  const run = useCallback(
    (event: KeyboardEvent): boolean => {
      const action = keyActionOf(event, latest.current.inReader);
      const frame = frameRef.current;
      if (
        action === null ||
        frame === null ||
        (action === "send" && !(event.target instanceof Node && frame.contains(event.target))) ||
        !ownsKeys(frame, event.target)
      ) {
        return false;
      }
      repeating.current = event.repeat;
      event.preventDefault();
      latest.current.handlers[action]();
      return true;
    },
    [frameRef, repeating],
  );

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      run(event);
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [run]);

  return (event) => {
    if (
      event.currentTarget.closest(DOCK_SHEET) !== null &&
      run(event.nativeEvent) &&
      event.key === "Escape"
    ) {
      event.stopPropagation();
    }
  };
}
