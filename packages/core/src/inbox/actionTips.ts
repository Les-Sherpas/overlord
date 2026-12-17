import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";
import { actionTipsText } from "./actionTips.i18n";
import type { Closing, Window } from "./marks";

/** The words an explanation is written with: one todo (`this todo`) or a selection (`these 3 todos`), and their count. */
export type Words = {
  readonly these: string;
  readonly n: number;
  readonly todo: string;
  readonly scout: string;
  readonly main: string;
};

/** The words for `count` todos in the workspace's vocabulary. */
export function actionWords(vocab: Vocab, count: number): Words {
  return {
    main: word(vocab, "main-session", { sentence: true }),
    n: count,
    scout: word(vocab, "scout"),
    these:
      count === 1
        ? actionTipsText("theseOne", { todo: word(vocab, "todo") })
        : actionTipsText("theseMany", { n: count, todos: word(vocab, "todo", { count }) }),
    todo: word(vocab, "todo"),
  };
}

export const handOffLabel = () => actionTipsText("handOff");
export const handOffTip = (w: Words) =>
  actionTipsText("handOffTip", { main: w.main, n: w.n, these: w.these });

export const postponeLabel = () => actionTipsText("postpone");
export const postponeTip = (w: Words) => actionTipsText("postponeTip", { these: w.these });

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
    tip: (w) => actionTipsText("doneTip", { n: w.n }),
    tone: "success",
  },
  {
    state: "cancelled",
    tip: (w) => actionTipsText("cancelledTip", { n: w.n }),
    tone: "destructive",
  },
  {
    state: "stale",
    tip: (w) => actionTipsText("staleTip", { n: w.n }),
    tone: "default",
  },
  {
    state: "noise",
    tip: (w) => actionTipsText("noiseTip", { n: w.n, scout: w.scout, todo: w.todo }),
    tone: "default",
  },
];

/** A postpone window's entry in a menu. */
export const windowLabel = (w: Window) =>
  w.window === "forever"
    ? actionTipsText("forever")
    : actionTipsText("forWindow", { window: w.label });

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
