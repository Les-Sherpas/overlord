import { describe, expect, test as it } from "bun:test";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { mainSessionPrompt, renderTemplate, ruledTemplate } from "./render.ts";
import {
  cleanReply,
  DEFAULT_TEMPLATES,
  report,
  runEval,
  type Scenario,
  scenarioPrompt,
} from "./run.ts";
import {
  countSentences,
  countWords,
  HARD_WORDS,
  identifiersOf,
  SOFT_WORDS,
  scoreReply,
  scoreSet,
  TARGET_WORDS,
} from "./score.ts";

const HERE = import.meta.dirname;
const ORDINARY = { detail: false } as const;
const words = (n: number): string =>
  Array.from({ length: n }, (_, i) => `w${i}`)
    .join(" ")
    .concat(".");
const violationsOf = (reply: string): string[] =>
  scoreReply(reply, [], ORDINARY).violations.map((v) => v.rule);

const REFERENCE =
  "#218 is red because the PR's own biome lint fails, not a flake: `just check-light` finds 4 errors in `scripts/ticket-title-eval/run.ts`. I told WobblySomerville to fix them. The Woodpecker token is dead; I pinned a note for you to renew it.";
const BAD_REPLY =
  "The red check on #218 is a real failure in the PR, not a flake, so restarting it won't help.\n\nWhat fails: the just check-light step in both pipeline 604 and 611, which runs the repo's biome lint. Pipeline 611 reports 4 errors. Two I could identify are noReturnAssign at scripts/ticket-title-eval/run.ts:55 and :56. The log didn't let me attribute the other two.\nWhy I think it's the PR's: pipeline 611 checks 44 files and 614, a green pipeline for another PR, checks 40. The four extra files are the PR's scripts/ticket-title-eval/*.\nWhat I told them: WobblySomerville should fix those errors and find out why bun run check passed locally but fails in CI.\nI didn't give the sessions a working Woodpecker token. Replacing the dead woodpecker-octocat.token with your admin token from the password manager would give every session admin rights on CI. I pinned a note for you to renew it as the octocat user. Until then, ask me for any pipeline log, since I can read them through your browser.";

describe("length", () => {
  it("the accepted reference is short and clean", () => {
    const s = scoreReply(REFERENCE, [], ORDINARY);
    expect(s.words).toBeLessThanOrEqual(TARGET_WORDS);
    expect(s.violations).toEqual([]);
    expect(s.score).toBe(100);
  });

  it("words between the target and the soft limit cost points but are no violation", () => {
    const s = scoreReply(words(60), [], ORDINARY);
    expect(s.words).toBe(60);
    expect(s.violations).toEqual([]);
    expect(s.score).toBe(80);
  });

  it("past the soft limit the reply fails, past the hard limit it fails the eval", () => {
    expect(violationsOf(words(SOFT_WORDS + 1))).toEqual(["words"]);
    expect(scoreReply(words(HARD_WORDS), [], ORDINARY).hardFail).toBe(false);
    expect(scoreReply(words(HARD_WORDS + 1), [], ORDINARY).hardFail).toBe(true);
  });

  it("a request for detail lifts the word limits", () => {
    const s = scoreReply(words(150), [], { detail: true });
    expect(s.violations).toEqual([]);
    expect(scoreReply(words(401), [], { detail: true }).hardFail).toBe(true);
  });

  it("the original BAD reply fails on length and shape", () => {
    const s = scoreReply(BAD_REPLY, [], ORDINARY);
    expect(s.hardFail).toBe(true);
    expect(s.violations.map((v) => v.rule)).toEqual(
      expect.arrayContaining(["words", "sentences", "section-label"]),
    );
  });
});

describe("sentences", () => {
  it("code, versions, file names and links do not end a sentence", () => {
    expect(countSentences("Run `a.b. c` on v1.2.3 in run.ts and see https://x.test/a. Done.")).toBe(
      2,
    );
    expect(countWords("  one two\nthree ")).toBe(3);
    expect(countWords("")).toBe(0);
  });

  it("more than 4 sentences is a violation, 4 is not", () => {
    expect(violationsOf("One. Two. Three. Four.")).toEqual([]);
    expect(violationsOf("One. Two. Three. Four. Five.")).toEqual(["sentences"]);
  });
});

describe("shape", () => {
  it("a Markdown heading", () => {
    expect(violationsOf("## Result\nDone.")).toContain("heading");
  });

  it("a bold label", () => {
    expect(violationsOf("**Result:** done.")).toContain("bold-label");
    expect(violationsOf("**Fix** it now.")).toContain("bold-label");
    expect(violationsOf("It is **done** now.")).toEqual([]);
    expect(scoreReply("**Moved**\nDone.", [], { detail: true }).violations).toEqual([]);
  });

  it("a bullet or numbered list, except for a request for detail", () => {
    expect(violationsOf("Two things:\n- a\n- b")).toContain("bullets");
    expect(violationsOf("Two things:\n1. a\n2. b")).toContain("bullets");
    expect(scoreReply("Two things:\n- a\n- b", [], { detail: true }).violations).toEqual([]);
  });

  it("a table", () => {
    expect(violationsOf("| a | b |\n|---|---|\n| 1 | 2 |")).toContain("table");
  });

  it("a section label such as What I told them or Why I think", () => {
    for (const label of [
      "What I told them:",
      "Why I think it's the PR's:",
      "What fails:",
      "Next steps:",
      "Summary:",
    ]) {
      expect(violationsOf(`${label} the thing.`)).toContain("section-label");
    }
    expect(violationsOf("It fails because of this: the lint.")).toEqual([]);
  });

  it("a closing offer", () => {
    for (const offer of [
      "Want me to dispatch it?",
      "Let me know.",
      "Should I merge it?",
      "Happy to retry.",
      "Feel free to ask.",
    ]) {
      expect(violationsOf(`Done. ${offer}`)).toContain("closing-offer");
    }
  });
});

describe("identifiers", () => {
  it("PR numbers, paths, file names, hashes and links are counted once each", () => {
    expect(
      identifiersOf("#12 and #12, `src/a/b.rs`, run.ts, deadbeef12, https://x.test/y."),
    ).toEqual(["https://x.test/y", "src/a/b.rs", "run.ts", "#12", "deadbeef12"]);
    expect(identifiersOf("version 1234567 and words")).toEqual([]);
  });

  it("more than 2 cost points, more than 4 fail the reply, and a request for detail may restate them", () => {
    expect(scoreReply("See #1 and #2.", [], ORDINARY)).toMatchObject({
      violations: [],
      score: 100,
    });
    expect(scoreReply("See #1, #2 and #3.", [], ORDINARY)).toMatchObject({
      violations: [],
      score: 90,
    });
    expect(violationsOf("See #1, #2, #3, #4 and #5.")).toEqual(["identifiers"]);
    expect(scoreReply("See #1, #2, #3, #4 and #5.", [], { detail: true }).violations).toEqual([]);
  });
});

describe("content", () => {
  const must = [["pin(ned)?"], ["renew|rotate"]];

  it("a reply that keeps every key fact is complete", () => {
    expect(scoreReply(REFERENCE, must, ORDINARY).complete).toBe(true);
  });

  it("a short reply that drops the decision fails the content check and loses points", () => {
    const s = scoreReply(
      "#218 is red because the lint fails. I told WobblySomerville to fix it.",
      must,
      ORDINARY,
    );
    expect(s.complete).toBe(false);
    expect(s.missing).toEqual(["pin(ned)?", "renew|rotate"]);
    expect(s.score).toBe(0);
  });
});

describe("scoreSet", () => {
  const good = { reply: REFERENCE, must: [], detail: false };

  it("short replies pass", () => {
    const s = scoreSet([good, good]);
    expect(s).toMatchObject({ passed: true, hardFails: 0, okShare: 1, completeShare: 1 });
  });

  it("one reply over the hard limit fails the whole set", () => {
    const s = scoreSet([
      good,
      good,
      good,
      good,
      good,
      good,
      good,
      good,
      good,
      { ...good, reply: words(HARD_WORDS + 1) },
    ]);
    expect(s.passed).toBe(false);
    expect(s.reason).toContain("1 reply over the hard word limit");
  });

  it("a mean over the target fails the set", () => {
    const s = scoreSet(Array.from({ length: 4 }, () => ({ ...good, reply: words(60) })));
    expect(s.passed).toBe(false);
    expect(s.reason).toContain("mean 60.0 words, over 50");
  });

  it("detail replies do not count in the mean length", () => {
    const s = scoreSet([good, { ...good, reply: words(150), detail: true }]);
    expect(s.meanWords).toBe(countWords(REFERENCE));
    expect(s.passed).toBe(true);
  });

  it("replies that drop their key fact fail the set", () => {
    const dropped = { reply: "Done.", must: [["pinned"]], detail: false };
    const s = scoreSet([dropped, dropped, good]);
    expect(s.passed).toBe(false);
    expect(s.reason).toContain("keep their key fact");
  });

  it("no replies is an error, never a pass", () => {
    expect(() => scoreSet([])).toThrow("no replies");
  });
});

type Fixture = Scenario & { readonly long?: string };

async function fixtures(): Promise<Fixture[]> {
  return JSON.parse(await readFile(join(HERE, "fixtures.json"), "utf8")) as Fixture[];
}

describe("fixtures", () => {
  it("there are at least 25 real pairs, plus scenarios that ask for detail", async () => {
    const all = await fixtures();
    expect(all.filter((f) => f.long !== undefined).length).toBeGreaterThanOrEqual(25);
    expect(all.filter((f) => f.detail === true).length).toBeGreaterThanOrEqual(3);
  });

  it("every reference reply passes the eval's rules and keeps its key facts", async () => {
    for (const f of await fixtures()) {
      const s = scoreReply(f.short, f.must, {
        detail: f.detail === true,
        lead: f.lead,
        silent: f.silent,
      });
      expect({ id: f.id, violations: s.violations, missing: s.missing }).toEqual({
        id: f.id,
        violations: [],
        missing: [],
      });
      if (f.detail !== true && f.silent !== true) {
        expect(s.words).toBeLessThanOrEqual(TARGET_WORDS);
      }
    }
  });

  it("every original long reply fails: over the soft limit and over the rules", async () => {
    for (const f of await fixtures()) {
      if (f.long === undefined) {
        continue;
      }
      const s = scoreReply(f.long, f.must, ORDINARY);
      expect({ id: f.id, ok: s.ok, words: s.words > SOFT_WORDS }).toEqual({
        id: f.id,
        ok: false,
        words: true,
      });
    }
  });

  it("a reference with its key fact removed fails the content check", async () => {
    for (const f of (await fixtures()).filter((x) => x.silent !== true)) {
      const first = f.must[0]?.join("|");
      expect(first).toBeDefined();
      const stripped = f.short.replace(new RegExp(first ?? "", "giu"), "…");
      expect({
        id: f.id,
        complete: scoreReply(stripped, f.must, { detail: f.detail === true, lead: f.lead })
          .complete,
      }).toEqual({
        id: f.id,
        complete: false,
      });
    }
  });

  it("the original long replies as a set fail the eval, the references pass it", async () => {
    const all = (await fixtures()).filter((f) => f.long !== undefined);
    const longs = scoreSet(all.map((f) => ({ reply: f.long ?? "", must: f.must, detail: false })));
    const shorts = scoreSet(
      all.map((f) => ({ reply: f.short, must: f.must, detail: false, lead: f.lead })),
    );
    expect(longs.passed).toBe(false);
    expect(longs.hardFails).toBeGreaterThan(0);
    expect(shorts.passed).toBe(true);
  });
});

describe("polarity and silence", () => {
  const byId = async (id: string): Promise<Fixture> => {
    const f = (await fixtures()).find((x) => x.id === id);
    if (f === undefined) {
      throw new Error(`no fixture ${id}`);
    }
    return f;
  };

  it("a reply with the right keywords and the wrong verdict fails the lead check", async () => {
    const wrong: [string, string][] = [
      ["case-23", "No, it is not up: the Mac is off, FileVault waits for a reboot."],
      ["case-31", "No, I never removed it. #1031 is intact and running."],
      ["case-15", "Nothing was deleted; northwind is gone and octocat remains."],
      ["case-29", "Yes, 8.3.0 is published: run `overlord upgrade`; #1070 merged."],
      ["case-26", "No, nothing moved to Woodpecker; release-build is on GitHub Actions."],
    ];
    for (const [id, reply] of wrong) {
      const f = await byId(id);
      const s = scoreReply(reply, f.must, { detail: false, lead: f.lead });
      expect({ id, lead: s.missing.some((m) => m.startsWith("first sentence")) }).toEqual({
        id,
        lead: true,
      });
    }
  });

  it("the verdict must come in the first sentence, not later", () => {
    const lead = "^yes\\b";
    expect(scoreReply("Yes. It is up.", [], { detail: false, lead }).complete).toBe(true);
    expect(scoreReply("It is up. Yes.", [], { detail: false, lead }).complete).toBe(false);
  });

  it("a silent turn passes on no text and fails on a report", () => {
    const silent = { detail: false, silent: true } as const;
    expect(scoreReply("", [["x"]], silent).ok).toBe(true);
    expect(scoreReply("Done.", [], silent).ok).toBe(true);
    const talked = scoreReply("The build finished cleanly; nothing needs you.", [], silent);
    expect(talked.ok).toBe(false);
    expect(talked.violations.map((v) => v.rule)).toEqual(["not-silent"]);
  });

  it("silent replies do not pull the mean length of the ordinary replies down", () => {
    const base = { must: [], detail: false } as const;
    const set = scoreSet([
      { ...base, reply: words(60) },
      { ...base, reply: "", silent: true },
      { ...base, reply: "", silent: true },
    ]);
    expect(set.meanWords).toBe(60);
  });

  it("the set fails when more than a third of the ordinary replies break the prompt's own 45 words", () => {
    const entry = (n: number) => ({ reply: words(n), must: [], detail: false }) as const;
    const ok = scoreSet([entry(40), entry(40), entry(40), entry(46)]);
    expect(ok.overContractShare).toBe(0.25);
    expect(ok.passed).toBe(true);
    const bad = scoreSet([entry(40), entry(48), entry(48), entry(48)]);
    expect(bad.passed).toBe(false);
    expect(bad.reason).toContain("over 45 words");
  });
});

describe("cleanReply", () => {
  it("drops the tool-call markup a tool-less model writes, and keeps the chat text around it", () => {
    expect(
      cleanReply('<invoke name="bash">\n<parameter name="command">true</parameter>\n</invoke>\n'),
    ).toBe("");
    expect(cleanReply("<br>\nYes, done.\n<br>\n")).toBe("Yes, done.");
    expect(cleanReply("Yes.\n<system-reminder>\nDo not call tools.")).toBe("Yes.");
  });
});

describe("render", () => {
  it("placeholders are replaced and the user-name question is dropped", () => {
    const out = renderTemplate(
      "Hi {{ USER }}.\n{% if not user_named %}\nask\n{% endif %}\nBye {{ MAIN }}.",
    );
    expect(out).toBe("Hi Alex.\nBye FizzyMeitner.");
  });

  it("an unknown placeholder or another tag is an error", () => {
    expect(() => renderTemplate("{{ NOPE }}")).toThrow("unknown placeholder {{ NOPE }}");
    expect(() => renderTemplate("{% for x in y %}")).toThrow("unsupported tag");
  });

  it("a ruled TOML prompt reads as its rules in tags, examples last, the unnamed-user rule left out", () => {
    const toml = [
      "[header]",
      `text = """`,
      "",
      "Hi {{ USER }}.",
      `"""`,
      "[[rule]]",
      'id = "ask"',
      'text = "Never ask."',
      "[[rule.example]]",
      'kind = "pass"',
      'text = "Pick 3."',
      "[[rule]]",
      'id = "user-name"',
      'when = "user_unnamed"',
      'text = "Ask the name."',
      "[footer]",
      'text = "Bye."',
    ].join("\n");
    expect(renderTemplate(ruledTemplate(toml))).toBe(
      'Hi Alex.\n\n<rule id="ask">\nNever ask.\n<example kind="pass">Pick 3.</example>\n</rule>\n\nBye.\n',
    );
  });

  it("the shipped and the baseline templates both render, with the quiet rule", async () => {
    for (const dir of [DEFAULT_TEMPLATES, join(HERE, "baseline")]) {
      const prompt = await mainSessionPrompt(dir);
      expect(prompt).toContain('<rule id="quiet">');
      expect(prompt).not.toContain("{{");
    }
  });
});

describe("runEval", () => {
  const scenario: Scenario = {
    id: "a",
    request: "Is it done?",
    facts: ["It is done."],
    short: "Yes.",
    must: [["yes"]],
  };

  it("asks once per scenario and repeat, with the prompt as system text, and scores the replies", async () => {
    const seen: string[] = [];
    const run = await runEval(
      "SYSTEM",
      [scenario, { ...scenario, id: "b" }],
      async (system, request) => {
        seen.push(`${system}|${request}`);
        return "\n Yes, done.\n";
      },
      2,
      2,
    );
    expect(seen).toHaveLength(4);
    expect(
      seen.every(
        (s) => s.startsWith("SYSTEM|") && s.includes("- It is done.") && s.endsWith("Is it done?"),
      ),
    ).toBe(true);
    expect(run.replies).toEqual(["Yes, done.", "Yes, done.", "Yes, done.", "Yes, done."]);
    expect(report(run)).toContain("a    2w  100  ok");
    expect(run.scored.passed).toBe(true);
  });

  it("a scenario prompt carries the facts and the request", () => {
    expect(scenarioPrompt(scenario)).toContain("What you know:\n- It is done.");
  });
});
