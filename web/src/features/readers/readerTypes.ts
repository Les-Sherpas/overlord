import type { ReaderTab } from "@overlord/core/dock/readers";
import type { ReactNode } from "react";

/** The list shows a filter field once it holds more entries than this. */
export const FILTER_ABOVE = 12;

export type ReaderEntry = {
  /** Entry id (`askEntryId`, `userApprovalEntryId`, `nodeApprovalEntryId`, a blocker's id). */
  readonly id: string;
  /** The `ReaderGroup.key` it is listed under. */
  readonly group: string;
  /** Who + ticket + title: the filter matches every word of its text, case-insensitively. */
  readonly filterText: string;
  /** Default true. `advance()` skips entries that are false. */
  readonly unanswered?: boolean;
};

/** A sticky group head of the list ("ASKS", "APPROVALS"). */
export type ReaderGroup = { readonly key: string; readonly heading: string };

export type ReaderControls = {
  /** The entry left the live list while open (answered or cleared elsewhere). */
  readonly gone: boolean;
  /** After an answer: the next unanswered entry's reader, or the list (empty state) after the last. */
  readonly advance: () => void;
  /** Back to the list, cursor on this row. */
  readonly back: () => void;
};

export type ReaderView = {
  /** The reader's title, also its region name. */
  readonly heading: string;
  /** The line above the title (who, ticket, age, chips, id). */
  readonly meta?: ReactNode;
  /** Scrolls under the pinned action bar. */
  readonly body: ReactNode;
  /** The pinned action bar; mark the primary button `data-reader-primary` (⌘↵ clicks it). */
  readonly actions: ReactNode;
  /** Key hints in the bar, hidden below 1100px. */
  readonly hint?: ReactNode;
};

export type ReaderPushProps<E extends ReaderEntry> = {
  readonly tab: ReaderTab;
  /** "Questions" | "Blockers": the back control's label. */
  readonly title: string;
  /** "Question" | "Blocker": announced as "Question 3 of 6" on entry. */
  readonly noun: string;
  /** The `role="status"` banner's copy when the open entry is gone. */
  readonly goneText: (entry: E) => ReactNode;
  readonly groups: readonly ReaderGroup[];
  /** The live entries in display order. */
  readonly entries: readonly E[];
  /** The list head's facts: "5 asks · 1 approvals" / "4 open". */
  readonly headline: ReactNode;
  /** The row's content; the frame owns the `<li>`, the open button, the cursor and the chevron. */
  readonly renderRow: (entry: E) => ReactNode;
  readonly renderReader: (entry: E, controls: ReaderControls) => ReaderView;
};
