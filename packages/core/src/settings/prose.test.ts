import { describe, expect, it } from "vitest";
import { foldNote, spans } from "./prose";

describe("spans", () => {
  it("takes the text between backticks as code, in order, and drops the backticks", () => {
    expect(spans("Never `--admin`, or `git push` to main.")).toEqual([
      { code: false, text: "Never " },
      { code: true, text: "--admin" },
      { code: false, text: ", or " },
      { code: true, text: "git push" },
      { code: false, text: " to main." },
    ]);
  });

  it("leaves a lone backtick as prose", () => {
    expect(spans("a ` b")).toEqual([{ code: false, text: "a ` b" }]);
  });
});

describe("foldNote", () => {
  const LONG = `A sentence that fills the line. Then more that the first one does not say, which runs on to pass the length that a phone reads whole, and a little further still.`;

  it("keeps a short note whole", () => {
    expect(foldNote("Off: it stops. Notes stay.")).toEqual({
      head: "Off: it stops. Notes stay.",
      rest: "",
    });
  });

  it("folds a long note after its first sentence", () => {
    const { head, rest } = foldNote(LONG);
    expect(head).toBe("A sentence that fills the line.");
    expect(rest.startsWith("Then more")).toBe(true);
  });

  it("does not end a sentence inside backticks or after an abbreviation", () => {
    const text = `Runs a \`first. second\` check, e.g. on every merge, and says so in the log of the ticket it was run for. Then the rest, which a phone folds.`;
    expect(foldNote(text).head).toBe(
      "Runs a `first. second` check, e.g. on every merge, and says so in the log of the ticket it was run for.",
    );
  });

  it("keeps one long sentence whole", () => {
    const one = `${"word ".repeat(40)}end.`;
    expect(foldNote(one)).toEqual({ head: one, rest: "" });
  });
});
