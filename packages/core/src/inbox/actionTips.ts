import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";
import type { Closing, WINDOWS } from "./marks";

/** One of the postpone windows (`WINDOWS`). */
export type Window = (typeof WINDOWS)[number];

/** The words an explanation is written with: one todo (`this todo`, `it`) or a selection (`these 3 todos`, `them`). */
export type Words = {
  readonly these: string;
  readonly it: string;
  readonly todo: string;
  readonly scout: string;
  readonly main: string;
};

/** The words for `count` todos in the workspace's vocabulary. */
export function actionWords(vocab: Vocab, count: number): Words {
  return {
    it: count === 1 ? "it" : "them",
    main: word(vocab, "main-session", { sentence: true }),
    scout: word(vocab, "scout"),
    these:
      count === 1
        ? `this ${word(vocab, "todo")}`
        : `these ${count} ${word(vocab, "todo", { count })}`,
    todo: word(vocab, "todo"),
  };
}

export const HAND_OFF_LABEL = "Hand off";
export const handOffTip = (w: Words) =>
  `Send ${w.these}, with source and context, to the ${w.main}, who picks ${w.it} up.`;

export const POSTPONE_LABEL = "Postpone";
export const postponeTip = (w: Words) =>
  `Hide ${w.these} for a while: back in the inbox when the time is up.`;

/** A mark's tone: the two final verdicts coloured (done green, cancelled red), the rest plain. */
export type MarkTone = "default" | "success" | "destructive";

/** The marks, in the user's order: the two final verdicts coloured (done green, cancelled red), then stale and noise. */
export const MARKS: readonly {
  readonly state: Closing;
  readonly tone: MarkTone;
  readonly tip: (w: Words) => string;
}[] = [
  {
    state: "done",
    tip: (w) => `The work is finished. Closes ${w.it}.`,
    tone: "success",
  },
  {
    state: "cancelled",
    tip: (w) => `Won't be done: called off on purpose. Closes ${w.it}.`,
    tone: "destructive",
  },
  {
    state: "stale",
    tip: (w) => `Was real but no longer matters: time overtook ${w.it}. Closes ${w.it}.`,
    tone: "default",
  },
  {
    state: "noise",
    tip: (w) =>
      `The ${w.scout} was wrong: never a real ${w.todo}. Closes ${w.it} and teaches the ${w.scout}.`,
    tone: "default",
  },
];

/** A postpone window's entry in a menu. */
export const windowLabel = (w: Window) => (w.label === "forever" ? "Forever" : `For ${w.label}`);

/**
 * What the entries do, and why one wouldn't apply (`null`: it does). `count` is
 * how many todos they act on, for their explanations.
 */
export type Handlers = {
  readonly count: number;
  readonly handOff: { readonly run: () => void; readonly why: string | null };
  readonly postpone: (w: Window) => void;
  readonly postponeWhy: (w: Window) => string | null;
  readonly mark: (s: Closing) => void;
  readonly markWhy: (s: Closing) => string | null;
};
