import type { Chip } from "./chips";

/** One completion offered above the composer: what it shows, and the word it puts in place of the typed one. */
export type Suggestion = {
  readonly key: string;
  readonly label: string;
  readonly detail?: string;
  /** Replaces the word under the caret, from the `/` or the `@`, when it makes no chip. */
  readonly insert: string;
  /** Enter sends it at once: a command that takes no input. */
  readonly runs?: boolean;
  /** The chip the typed word becomes (`chips.ts`): a skill, a command, a file, a ticket. */
  readonly chip?: Chip;
};
