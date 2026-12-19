import type { Question } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { answeredCall, answerWords } from "../chat/answers";
import { answerSaid, questionKindLine, questionTaps, valueProblem } from "./question";

const opt = (id: string, label = id) => ({ id, label, why: null });
const base = { context: [], id: "q", recommendation: null, title: "Q?" };
const choice = (n: number): Question => ({
  ...base,
  options: Array.from({ length: n }, (_, i) => opt(`o${i}`)),
  recommended: "o1",
  template: "choice",
});

describe("questionTaps", () => {
  it("offers a go as Go (the irreversible one) and Not now", () => {
    const taps = questionTaps({ ...base, reversal: "r", sets_going: "s", template: "go" });
    expect(taps?.map((t) => [t.label, t.data, t.emphasis])).toEqual([
      ["Go", { action: "go" }, "danger"],
      ["Not now", { action: "hold" }, undefined],
    ]);
  });

  it("offers a choice of up to three options, the recommended one as primary, and no more", () => {
    expect(questionTaps(choice(3))?.map((t) => [t.data, t.emphasis])).toEqual([
      [{ choice: "o0" }, undefined],
      [{ choice: "o1" }, "default"],
      [{ choice: "o2" }, undefined],
    ]);
    expect(questionTaps(choice(4))).toBeNull();
  });

  it("leaves every other template to its reader", () => {
    expect(questionTaps({ ...base, command: "x", template: "done" })).toBeNull();
    expect(questionTaps({ ...base, decisions: [], template: "multi" })).toBeNull();
  });
});

describe("questionKindLine", () => {
  it("names each template's answer for the row", () => {
    expect(questionKindLine({ ...base, reversal: "r", sets_going: "s", template: "go" })).toBe(
      "Go · Not now",
    );
    expect(questionKindLine(choice(3))).toBe("Choice · 3 options");
    expect(
      questionKindLine({
        ...base,
        decisions: [1, 2, 3, 4].map((n) => ({
          id: `d${n}`,
          options: [opt("a"), opt("b")],
          recommended: "a",
          title: "t",
        })),
        template: "multi",
      }),
    ).toBe("Multi · 4 decisions");
    expect(
      questionKindLine({ ...base, default: null, input: "text", label: "l", template: "value" }),
    ).toBe("Value");
    expect(
      questionKindLine({ ...base, attachments: [], template: "draft", text: "t", to: "x" }),
    ).toBe("Draft · Send · Hold");
    expect(questionKindLine({ ...base, command: "c", template: "done" })).toBe("Done");
  });
});

describe("valueProblem", () => {
  it("refuses an empty value, a non-number and a date that is not a day", () => {
    expect(valueProblem("text", "  ")).not.toBeNull();
    expect(valueProblem("text", "anything")).toBeNull();
    expect(valueProblem("number", "12.5")).toBeNull();
    expect(valueProblem("number", "ten")).not.toBeNull();
    expect(valueProblem("number", "Infinity")).not.toBeNull();
    expect(valueProblem("date", "2026-12-24")).toBeNull();
    expect(valueProblem("date", "2026-02-30")).not.toBeNull();
    expect(valueProblem("date", "24/12/2026")).not.toBeNull();
  });
});

describe("answerSaid", () => {
  it("words a choice by its label and a multi by each decision's title", () => {
    expect(answerSaid(choice(3), { choice: "o2", note: "ok" })).toEqual(["Chose: o2", "Note: ok"]);
    expect(
      answerSaid(
        {
          ...base,
          decisions: [
            { id: "x", options: [opt("a", "Alpha"), opt("b")], recommended: "a", title: "Which?" },
          ],
          template: "multi",
        },
        { x: "a" },
      ),
    ).toEqual(["Which? → Alpha"]);
  });

  it("says whether a draft went as drafted, edited, or was held", () => {
    const draft: Question = { ...base, attachments: [], template: "draft", text: "hi", to: "x" };
    expect(answerSaid(draft, { action: "send", text: "hi" })).toEqual(["Sent as drafted"]);
    expect(answerSaid(draft, { action: "send", text: "hello" })).toEqual(["Sent, edited"]);
    expect(answerSaid(draft, { action: "hold" })).toEqual(["Held: not sent"]);
  });
});

describe("a question's answer in the chat", () => {
  const ANSWERED =
    '[ask release] the user answered "Release 13.2?":\nGo: the release\nNote: after lunch\n\n```json\n{\n  "action": "go"\n}\n```';
  it("reads as the user's own words, titled", () => {
    expect(answeredCall(ANSWERED)).toBe("release");
    expect(answerWords(ANSWERED)).toBe(
      'Answered "Release 13.2?":\n- Go: the release\n- Note: after lunch',
    );
  });

  it("says a dismissal of a question by its title", () => {
    expect(
      answerWords(
        '[ask release] the user dismissed your question "Release 13.2?" without answering it. Don\'t ask it again unless something changed.',
      ),
    ).toBe('Dismissed your question "Release 13.2?" without answering it.');
  });
});
