import { MAC_BY_AGENT } from "@/lib/keys";

/** The Alt key as a hint spells it before another key: `⌥Enter` on a Mac, `Alt+Enter` elsewhere. */
export const ALT = MAC_BY_AGENT ? "⌥" : "Alt+";
export const SHIFT = MAC_BY_AGENT ? "⇧" : "Shift+";
/** The Control key as a hint spells it before another key: `⌃Enter` on a Mac, `Ctrl+Enter` elsewhere. */
export const CTRL = MAC_BY_AGENT ? "⌃" : "Ctrl+";
/** The key held with Enter to take its other destination (`composerKeys.ts`): `⌘Enter` on a Mac, `Ctrl+Enter` elsewhere. */
export const INVERT = MAC_BY_AGENT ? "⌘" : "Ctrl+";
/** The Alt key as a screen reader says it. */
// i18n-ignore: keyboard key name
export const ALT_NAME = MAC_BY_AGENT ? "Option" : "Alt";
