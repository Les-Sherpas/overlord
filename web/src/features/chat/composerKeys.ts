import { type Delivery, invertedOf } from "@overlord/core/chat/delivery";
import { nextHighlight } from "@overlord/core/chat/highlight";
import type { SlashToken } from "@overlord/core/chat/slash";
import type { Suggestion } from "@overlord/core/chat/suggestion";
import type { KeyboardEvent } from "react";

type Key = KeyboardEvent<HTMLTextAreaElement>;

/** What the composer's keys act on: the box's text, its suggestions, and the actions a key calls. */
export type ComposerKeys = {
  readonly busy: boolean;
  /** Where Enter sends while a turn runs: the route control's checked destination; null when idle. */
  readonly route: Delivery | null;
  readonly text: string;
  readonly items: readonly Suggestion[];
  /** The highlighted suggestion's place in `items`. */
  readonly at: number;
  readonly slash: SlashToken | null;
  readonly ticket: { readonly query: string } | null;
  readonly highlight: (index: number) => void;
  readonly dismiss: () => void;
  readonly choose: (item: Suggestion) => void;
  /** omp's proposed next message, drawn as ghost text in the empty box; null when none shows. */
  readonly ghost: string | null;
  /** Tab or Right: insert the ghost into the box, unsent. */
  readonly acceptGhost: () => void;
  /** Esc: hide the ghost until omp proposes another. */
  readonly dismissGhost: () => void;
  readonly send: (raw: string, delivery: Delivery | null) => void;
  readonly armOrStop: (by: "key") => void;
};

/** Enter with no modifier, which sends (or accepts the highlighted suggestion). */
const plainEnter = (event: Key): boolean =>
  event.key === "Enter" && !event.shiftKey && !event.altKey && !event.ctrlKey;

/** Ctrl+Enter or ⌘Enter, with no other modifier: Enter's other destination while a turn runs (Steer by default). */
const invertKey = (event: Key): boolean =>
  event.key === "Enter" && event.ctrlKey !== event.metaKey && !event.altKey && !event.shiftKey;

/** Ctrl+Q with no other modifier, the agent's `app.message.followUp` key: queues while a turn runs. */
const queueKey = (event: Key): boolean =>
  event.ctrlKey &&
  !event.altKey &&
  !event.metaKey &&
  !event.shiftKey &&
  event.key.toLowerCase() === "q";

/** Enter without Shift, which sends from the box: on touch, Enter is a new line and the buttons send. */
const sendsOnEnter = (event: Key): boolean =>
  event.key === "Enter" &&
  !event.shiftKey &&
  globalThis.matchMedia?.("(pointer: coarse)").matches !== true;

/**
 * A lone `$` (a price, a shell variable) or a lone `/` mid-sentence (`a / b`) is not yet a choice: Enter sends the
 * message, Tab chooses.
 */
const loneSign = (keys: ComposerKeys, event: Key): boolean =>
  (keys.ticket?.query === "" || (keys.slash?.inline === true && keys.slash.query === "")) &&
  event.key === "Enter";

/** Enter on a command that runs as it is sends it; any other choice is written into the box. */
function accept(keys: ComposerKeys, event: Key, item: Suggestion): void {
  event.preventDefault();
  if (event.key === "Enter" && item.runs === true) {
    keys.send(item.insert, keys.busy ? "steer" : null);
  } else {
    keys.choose(item);
  }
}

/** The suggestion menu's keys: arrows, the accept key, and the dismiss key. True when it took the event. */
function menuKey(keys: ComposerKeys, event: Key, item: Suggestion | undefined): boolean {
  if (item === undefined || loneSign(keys, event)) {
    return false;
  }
  if (event.key === "ArrowDown" || event.key === "ArrowUp") {
    event.preventDefault();
    keys.highlight(nextHighlight(keys.at, event.key === "ArrowDown" ? 1 : -1, keys.items.length));
    return true;
  }
  if (event.key === "Tab" || plainEnter(event)) {
    accept(keys, event, item);
    return true;
  }
  if (event.key === "Escape") {
    event.preventDefault();
    keys.dismiss();
    return true;
  }
  return false;
}

/** The ghost text's keys: Tab or Right inserts it, Esc hides it; any other key is the box's. True when it took the event. */
function ghostKey(keys: ComposerKeys, event: Key): boolean {
  const bare = !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey;
  if (keys.ghost === null || !bare) {
    return false;
  }
  if (event.key === "Tab" || event.key === "ArrowRight") {
    event.preventDefault();
    keys.acceptGhost();
    return true;
  }
  if (event.key === "Escape") {
    event.preventDefault();
    keys.dismissGhost();
    return true;
  }
  return false;
}

/** The composer's own keys: send, steer, follow up, stop. */
function composerKey(keys: ComposerKeys, event: Key): void {
  if (event.key === "Escape" && keys.busy) {
    event.preventDefault();
    keys.armOrStop("key");
  } else if (invertKey(event)) {
    // The other destination than Enter's while a turn runs, a plain message while none does.
    event.preventDefault();
    keys.send(keys.text, keys.route === null ? null : invertedOf(keys.route));
  } else if (queueKey(event)) {
    event.preventDefault();
    keys.send(keys.text, keys.route === null ? null : "queue");
  } else if (sendsOnEnter(event)) {
    event.preventDefault();
    keys.send(keys.text, keys.route);
  }
}

/** A key pressed in the box: the suggestion menu takes it when it is open, then the ghost text, else the composer's own keys. */
export function onComposerKey(keys: ComposerKeys, event: Key): void {
  if (event.nativeEvent.isComposing) {
    return;
  }
  if (!menuKey(keys, event, keys.items[keys.at]) && !ghostKey(keys, event)) {
    composerKey(keys, event);
  }
}
