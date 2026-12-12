import { describe, expect, it } from "vitest";
import { howChanged } from "./useChipEditor";

const input = (inputType: string, init: InputEventInit = {}) =>
  new InputEvent("input", { inputType, ...init });

describe("how the box's text changed", () => {
  it.each([
    { before: "a", event: input("insertText"), how: "insert", name: "typed", value: "ab" },
    { before: "a", event: input("insertFromPaste"), how: "insert", name: "pasted", value: "abc" },
    {
      before: "a",
      event: input("insertLineBreak"),
      how: "insert",
      name: "a line break",
      value: "a\n",
    },
    { before: "ab", event: input("historyUndo"), how: "history", name: "an undo", value: "a" },
    { before: "a", event: input("historyRedo"), how: "history", name: "a redo", value: "ab" },
    {
      before: "ab",
      event: input("deleteContentBackward"),
      how: "other",
      name: "a deletion",
      value: "a",
    },
    { before: "ab", event: input("deleteByCut"), how: "other", name: "a cut", value: "a" },
    {
      before: "a",
      event: input("insertText", { isComposing: true }),
      how: "other",
      name: "a composition under way",
      value: "ab",
    },
    {
      before: "a",
      event: input("insertCompositionText"),
      how: "other",
      name: "a composition's text",
      value: "ab",
    },
  ] as const)("reads $name as $how", ({ before, event, how, value }) => {
    expect(howChanged({ before, event, value })).toBe(how);
  });

  it("reads a plain event by the text's length: longer is typed, never shorter or equal", () => {
    expect(howChanged({ before: "a", event: new Event("input"), value: "ab" })).toBe("insert");
    expect(howChanged({ before: "ab", event: new Event("input"), value: "a" })).toBe("other");
    expect(howChanged({ before: "a", event: new Event("input"), value: "a" })).toBe("other");
  });
});
