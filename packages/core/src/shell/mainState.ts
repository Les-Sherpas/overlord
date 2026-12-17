import type { Vocab } from "@overlord/api/vocab";
import { capitalise } from "../text";
import { stateWord } from "../vocab";
import { shellStateText } from "./shell.i18n";

/**
 * The main session as its block knows it: its name (to tell its own chat, never drawn), the one state worth a glance,
 * and its asks waiting on the user.
 */
export type MainState = {
  readonly name: string | null;
  readonly state: string;
  readonly tone: "working" | "idle" | "down";
  readonly asks: number;
};

/**
 * `sessions` undefined: not read yet, which says nothing about the main session (no "None yet" flash on every page
 * load). The state is in sentence case, as its chat header badge says it ("Idle"), so the two never differ in case.
 */
export function mainState(
  sessions:
    | readonly { session: string; main: boolean; running: boolean; working: boolean | null }[]
    | undefined,
  vocab: Vocab,
  asks: number,
): MainState {
  if (sessions === undefined) {
    return { asks, name: null, state: shellStateText("reading"), tone: "idle" };
  }
  const main = sessions.find((s) => s.main);
  if (main === undefined) {
    return { asks, name: null, state: shellStateText("noneYet"), tone: "idle" };
  }
  if (!main.running) {
    return { asks, name: main.session, state: shellStateText("notRunning"), tone: "down" };
  }
  return main.working === true
    ? {
        asks,
        name: main.session,
        state: capitalise(stateWord(vocab, "live", "working")),
        tone: "working",
      }
    : {
        asks,
        name: main.session,
        state: capitalise(stateWord(vocab, "live", "idle")),
        tone: "idle",
      };
}

/**
 * What the home item says aloud: the word, the asks waiting on the user right after it, the session's name, its state. axe's
 * label-in-name rule wants the visible text, the word then the count, as one run in the name; punctuation does not
 * break that run.
 */
export function homeName(mainWord: string, main: MainState): string {
  const who = main.name === null ? [] : [main.name];
  if (main.asks === 0) {
    return [mainWord, ...who, main.state].join(", ");
  }
  return [mainWord, shellStateText("asks", { n: main.asks }), ...who, main.state].join(", ");
}
