import { TYPE_SCALE } from "@overlord/core/tokens/typography";

/** A text column's design width, scaled with the app's type (`TYPE_SCALE`) so what fitted it still fits. */
const text = (px: number): number => Math.round(px * TYPE_SCALE);

/**
 * The column widths (px) the tables draw from, smallest first: a column picks the step that fits what it holds, so the
 * same kind of column is as wide in every table. `*_FLOOR` is the least a reader can drag a column to. Every step that
 * holds text grows with the type; the lone menu button does not.
 */
export const COL = {
  /** A column of an id or a count, down to `ID_FLOOR`. */
  ID: text(56),
  ID_FLOOR: text(40),
  /** The most an id column grows to in a table whose ids are short (sessions) and in one whose are long (inbox). */
  ID_CEILING_SHORT: text(160),
  ID_CEILING_LONG: text(320),
  /** A lone row menu button. */
  MENU: 48,
  /** A button or a few characters: the actions of a row, a duration. */
  NARROW: text(64),
  /** A short word or a count with its unit. */
  COMPACT: text(80),
  /** A word, a badge, the least a state or a link may be dragged to. */
  WORD: text(96),
  /** A progress badge's floor and size. */
  BADGE_FLOOR: text(104),
  BADGE: text(128),
  /** A task title's floor beside no panel, and a time. */
  TEXT_FLOOR: text(120),
  TIME: text(136),
  /** A state with its mark. */
  STATE: text(144),
  /** A name or a row's action buttons. */
  NAME: text(176),
  /** A title's floor. */
  TITLE_FLOOR: text(200),
  /** A pull request: its repository, number and merge slot on one line. */
  LINK: text(208),
  /** A status with its reason. */
  STATUS: text(224),
  /** A task, standing alone beside no panel. */
  TASK: text(240),
  /** A ticket's line. */
  TICKET: text(288),
} as const;
