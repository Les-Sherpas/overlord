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
