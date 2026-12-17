import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n/language";
import { actionWords, handOffTip, MARKS } from "./actionTips";

afterEach(() => setLanguage("en"));

const doneTip = (count: number) =>
  MARKS.find((m) => m.state === "done")?.tip(actionWords({}, count));

describe("the action tips' French", () => {
  it("agrees the pronoun with how many todos the action takes", () => {
    expect(handOffTip(actionWords({}, 1))).toBe(
      "Send this todo, with source and context, to the Main session, who picks it up.",
    );
    setLanguage("fr");
    expect(handOffTip(actionWords({}, 1))).toBe(
      "Envoyer cette action, avec source et contexte, à la Session principale, qui la prend en charge.",
    );
    expect(handOffTip(actionWords({}, 3))).toBe(
      "Envoyer ces 3 actions, avec source et contexte, à la Session principale, qui les prend en charge.",
    );
    expect(doneTip(1)).toBe("Le travail est terminé. La clôture.");
    expect(doneTip(3)).toBe("Le travail est terminé. Les clôture.");
  });
});
