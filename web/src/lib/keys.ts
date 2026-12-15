import { singleKeyApplies } from "@overlord/core/keys";
import { useSyncExternalStore } from "react";
import { type Keys, useHotkeys } from "react-hotkeys-hook";
import { storedSetting } from "./storedSetting";

/**
 * Whether `navigator.platform` names an Apple device: what the send and dock hints spell their keys by. The composer's
 * modifier hints read `MAC_BY_AGENT` instead, and the two can disagree on one device (an iPad's platform and user agent
 * have changed between iPadOS versions), so each hint keeps the check it was written with.
 */
export const MAC_BY_PLATFORM =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/u.test(navigator.platform);

/** Whether `navigator.userAgent` names an Apple device (an iPad's reads as a Mac): what the composer's hints read. */
export const MAC_BY_AGENT =
  typeof navigator !== "undefined" && /Mac|iPhone|iPad/u.test(navigator.userAgent);

/** The send shortcut (`isSendChord`) as this keyboard spells it: `aria` for `aria-keyshortcuts`, `shown` in a `<kbd>`. */
export const SEND_SHORTCUT = MAC_BY_PLATFORM
  ? { aria: "Meta+Enter", shown: "⌘↵" }
  : { aria: "Control+Enter", shown: "Ctrl↵" };

/** Whether a key press is the send chord: Enter with ⌘ or Ctrl held, either on any keyboard. */
export function isSendChord(event: {
  readonly key: string;
  readonly metaKey: boolean;
  readonly ctrlKey: boolean;
}): boolean {
  return event.key === "Enter" && (event.metaKey || event.ctrlKey);
}

const OVERLAY = '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]';

/** Where the switch for the one-character shortcuts is kept. */
const SINGLE_KEYS = "keys.single";

/**
 * The owner's switch for the page's one-character shortcuts (`/`, A), on until turned off: someone dictating or with a
 * tremor can set one off by accident, so WCAG 2.1.4 asks that they can be. A store that refuses keeps the choice for
 * this visit (`held`), whatever another tab stores meanwhile.
 */
const singleKeysSetting = storedSetting([SINGLE_KEYS], ([raw]) => raw !== "0");
let held: boolean | null = null;
let followingOtherTabs = false;

function singleKeysOn(): boolean {
  return held ?? singleKeysSetting.now();
}

/** Turn the page's one-character shortcuts on or off; every `useSingleKeys` reader follows. */
export function setSingleKeys(on: boolean): void {
  held = null;
  if (!singleKeysSetting.write(SINGLE_KEYS, on ? "1" : "0")) {
    held = on;
    singleKeysSetting.notify();
  }
}

/** Follows this tab's switch and, from the first reader on, another tab's. */
function subscribeSingleKeys(onFlip: () => void): () => void {
  if (!followingOtherTabs) {
    followingOtherTabs = true;
    singleKeysSetting.followOtherTabs();
  }
  return singleKeysSetting.subscribe(onFlip);
}

/** Whether the one-character shortcuts are on, for a control that names one or switches them. */
export function useSingleKeys(): boolean {
  return useSyncExternalStore(subscribeSingleKeys, singleKeysOn, () => true);
}

/**
 * Whether a one-character shortcut applies to `event` (`singleKeyApplies`). react-hotkeys-hook already skips a key typed
 * in a field.
 */
export function singleKey(event: KeyboardEvent): boolean {
  return singleKeyApplies(singleKeysOn(), event);
}

/** Whether a key the page reads applies to `event`: nothing handled it already, and no dialog or menu holds the page. */
export function pageOwns(event: KeyboardEvent): boolean {
  const target = event.target instanceof Element ? event.target : null;
  return (
    !event.defaultPrevented &&
    target?.closest(OVERLAY) == null &&
    document.querySelector(OVERLAY) === null
  );
}

/** Whether a one-character key the page reads (`/`, A, `[`…) applies to `event`: a `singleKey` the page owns. */
export function pageKey(event: KeyboardEvent): boolean {
  return singleKey(event) && pageOwns(event);
}

/** `run` on any of `keys` as the key types them (`/`, `[`, `arrowleft`), under `pageKey`'s rules. */
export function usePageKeys(keys: Keys, run: (event: KeyboardEvent) => void): void {
  useHotkeys(keys, run, { enabled: pageKey, ignoreModifiers: true, useKey: true });
}
