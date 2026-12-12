import { createContext } from "react";

/**
 * The page's one polite status region: a row says its write landed through it, and the search says how many settings
 * match, so a screen reader hears both without a live region on every row.
 */
export const Announce = createContext<(text: string) => void>(() => undefined);
