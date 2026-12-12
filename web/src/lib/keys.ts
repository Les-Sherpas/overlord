import { createSingleKeysSwitch, singleKeyApplies } from "@overlord/core/keys";
import { useSyncExternalStore } from "react";
import { type Keys, useHotkeys } from "react-hotkeys-hook";
import { browserStore } from "./storage";

const OVERLAY = '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]';

const singleKeys = createSingleKeysSwitch(browserStore);

/** Turn the page's one-character shortcuts on or off; every `useSingleKeys` reader follows. */
export const setSingleKeys = singleKeys.set;

function subscribeSingleKeys(onFlip: () => void): () => void {
  const unsubscribe = singleKeys.subscribe(onFlip);
  // Another tab's switch.
  window.addEventListener("storage", onFlip);
  return () => {
    unsubscribe();
    window.removeEventListener("storage", onFlip);
  };
}

/** Whether the one-character shortcuts are on, for a control that names one or switches them. */
export function useSingleKeys(): boolean {
  return useSyncExternalStore(subscribeSingleKeys, singleKeys.isOn, () => true);
}

/**
 * Whether a one-character shortcut applies to `event` (`singleKeyApplies`). react-hotkeys-hook already skips a key typed
 * in a field.
 */
export function singleKey(event: KeyboardEvent): boolean {
  return singleKeyApplies(singleKeys.isOn(), event);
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
