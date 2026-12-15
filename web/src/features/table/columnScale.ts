/**
 * The column widths (px) the tables draw from, smallest first: a column picks the step that fits what it holds, so the
 * same kind of column is as wide in every table. `*_FLOOR` is the least a reader can drag a column to.
 */
export const COL = {
  /** A column of an id or a count, down to `ID_FLOOR`. */
  ID: 56,
  ID_FLOOR: 40,
  /** The most an id column grows to in a table whose ids are short (sessions) and in one whose are long (inbox). */
  ID_CEILING_SHORT: 160,
  ID_CEILING_LONG: 320,
  /** A lone row menu button. */
  MENU: 48,
  /** A button or a few characters: the actions of a row, a duration. */
  NARROW: 64,
  /** A short word or a count with its unit. */
  COMPACT: 80,
  /** A word, a badge, the least a state or a link may be dragged to. */
  WORD: 96,
  /** A progress badge's floor and size. */
  BADGE_FLOOR: 104,
  BADGE: 128,
  /** A task title's floor beside no panel, and a time. */
  TEXT_FLOOR: 120,
  TIME: 136,
  /** A state with its mark. */
  STATE: 144,
  /** A pull request's link and checks. */
  LINK: 168,
  /** A name or a row's action buttons. */
  NAME: 176,
  /** A title's floor. */
  TITLE_FLOOR: 200,
  /** A status with its reason. */
  STATUS: 224,
  /** A task, standing alone beside no panel. */
  TASK: 240,
  /** A ticket's line. */
  TICKET: 288,
} as const;
