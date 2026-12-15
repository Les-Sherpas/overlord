/** A Mac's keyboard (an iPad's reads as one), whose modifier keys are spelled ⌃, ⌥ and ⇧. */
const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/u.test(navigator.userAgent);

/** The Alt key as a hint spells it before another key: `⌥Enter` on a Mac, `Alt+Enter` elsewhere. */
export const ALT = MAC ? "⌥" : "Alt+";
export const SHIFT = MAC ? "⇧" : "Shift+";
/** The Control key as a hint spells it before another key: `⌃Enter` on a Mac, `Ctrl+Enter` elsewhere. */
export const CTRL = MAC ? "⌃" : "Ctrl+";
/** The Alt key as a screen reader says it. */
export const ALT_NAME = MAC ? "Option" : "Alt";
