/**
 * The dock's two reader tabs, Questions and Blockers (variant A, "Push"): each shows its list, or the reader of one
 * entry at the dock's full width, never both. What a tab remembers while open is its `ReaderPlace`; the dock's state
 * keeps one per open reader tab (`DockState.readers`, rules in `state.ts`).
 */

/** The dock tabs that show a list or the reader of one item (variant A, "Push"). */
export type ReaderTab = "questions" | "blockers";

export const READER_TABS: readonly ReaderTab[] = ["questions", "blockers"];

export function isReaderTab(tab: string): tab is ReaderTab {
  return tab === "questions" || tab === "blockers";
}

/** Where a reader tab is: the list, or the reader of `item`. */
export type ReaderPlace = {
  readonly view: "list" | "reader";
  /** The entry the reader shows; in the list, the row the cursor is on (the last one read). null: none. */
  readonly item: string | null;
  /** The list's scrollTop when it was left, restored on return. */
  readonly scroll: number;
  /** The list's filter text ("" none). */
  readonly filter: string;
};

/** A reader tab just opened: the list, no cursor, at the top, unfiltered. */
export const LIST_PLACE: ReaderPlace = { filter: "", item: null, scroll: 0, view: "list" };

/** The entry id of ask `id` in the Questions tab. */
export function askEntryId(id: number): string {
  return `ask:${id}`;
}

/** The entry id of a user-facing approval `id` (`/api/approvals`) in the Questions tab. */
export function userApprovalEntryId(id: string | number): string {
  return `user:${id}`;
}

/** The entry id of a node approval keyed `key` (`/api/node-approvals`) in the Questions tab. */
export function nodeApprovalEntryId(key: string): string {
  return `node:${key}`;
}

/** Blockers: the blocker's own id (`BlockerJson.id`) is its entry id. */

/** The reading width these two tabs share by default, px. */
export const READING_WIDTH_PX = 600;
