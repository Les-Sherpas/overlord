import type { StringStore } from "./stringStore";

/** The owner's on/off switch for the page's one-character shortcuts, and its readers. */
export type SingleKeysSwitch = {
  readonly isOn: () => boolean;
  readonly set: (on: boolean) => void;
  /** Calls `onFlip` on every `set`; returns the unsubscribe. */
  readonly subscribe: (onFlip: () => void) => () => void;
};

/** Where the switch is kept. */
const SINGLE_KEYS = "keys.single";

/**
 * The owner's switch for the page's one-character shortcuts (`/`, A), on until turned off: someone dictating or with a
 * tremor can set one off by accident, so WCAG 2.1.4 asks that they can be. Kept in `store`; a store that refuses keeps
 * the choice for this visit (`held`).
 */
export function createSingleKeysSwitch(store: StringStore): SingleKeysSwitch {
  let held: boolean | null = null;
  const flipped = new Set<() => void>();
  return {
    isOn: () => held ?? store.read(SINGLE_KEYS) !== "0",
    set: (on) => {
      held = store.write(SINGLE_KEYS, on ? "1" : "0") ? null : on;
      for (const onFlip of flipped) {
        onFlip();
      }
    },
    subscribe: (onFlip) => {
      flipped.add(onFlip);
      return () => {
        flipped.delete(onFlip);
      };
    },
  };
}

/** The modifiers of a key press, as any platform's key event carries them. */
export type KeyModifiers = {
  readonly metaKey: boolean;
  readonly ctrlKey: boolean;
  readonly altKey: boolean;
};

/**
 * Whether a one-character shortcut applies to a key press: the owner keeps them on (`on`) and no modifier but Shift is
 * held (some layouts type `/` with it).
 */
export function singleKeyApplies(on: boolean, event: KeyModifiers): boolean {
  return on && !event.metaKey && !event.ctrlKey && !event.altKey;
}
