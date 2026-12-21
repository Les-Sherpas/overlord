// `bun test scripts/lavish-eval/lint.test.ts`: the lint's verdicts and its static pass over the committed pages, with no
// browser. The overflow rule's own test is overflow.test.ts.
import { describe, expect, test as it } from "bun:test";
import { join } from "node:path";
import { judge, lint } from "./lint.ts";
import { RULES } from "./types.ts";

const HERE = new URL(".", import.meta.url).pathname;

describe("judge", () => {
  it("passes a clean page and fails one with any finding", () => {
    expect(judge("good/a.html", [], true).ok).toBe(true);
    const v = judge("corpus/a.html", [{ detail: "#fff in color: #fff", rule: "colour" }], true);
    expect(v.ok).toBe(false);
    expect(v.line).toContain("colour");
  });
  it("wants a page of bad/ to fail its own rule and no other", () => {
    const colour = { detail: "x", rule: "colour" } as const;
    const font = { detail: "y", rule: "font" } as const;
    expect(judge("bad/colour.html", [colour, colour], true).ok).toBe(true);
    expect(judge("bad/colour.html", [], true).ok).toBe(false);
    expect(judge("bad/colour.html", [font], true).ok).toBe(false);
    expect(judge("bad/colour.html", [colour, font], true).ok).toBe(false);
  });
  it("skips the overflow sample without a browser", () => {
    expect(judge("bad/overflow.html", [], true).line).toStartWith("skip");
    expect(judge("bad/overflow.html", [], false).ok).toBe(false);
  });
});

describe("the committed pages", () => {
  it("agree with their rules: good/ and corpus/ pass, each bad/ page fails its own", async () => {
    const done = await lint({
      env: {},
      folders: ["good", "corpus", "bad"].map((f) => join(HERE, f)),
      kit: undefined,
      lavish: undefined,
      repo: join(HERE, "../.."),
      staticOnly: true,
    });
    expect(done.lines.filter((l) => l.startsWith("FAIL"))).toEqual([]);
    expect(done.ok).toBe(true);
  });
  it("has a bad page for every rule", async () => {
    const done = await lint({
      env: {},
      folders: [join(HERE, "bad")],
      kit: undefined,
      lavish: undefined,
      repo: join(HERE, "../.."),
      staticOnly: true,
    });
    expect(done.lines.length).toBe(RULES.length);
  });
});
