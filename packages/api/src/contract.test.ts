import { describe, expect, it } from "vitest";
import {
  zAssemblyV1,
  zBlastRadiusV1,
  zCompacted,
  zNavigated,
  zPartChangeV1,
  zPartWrittenV1,
  zRuleV1,
} from "./client/zod.gen";

/** What the generated validators take of overlordd's real answers: the sdk checks every response with them. */
describe("the generated answer schemas", () => {
  it("take a compaction as the agent answers it, its file details included", () => {
    const answer = {
      details: { modifiedFiles: ["src/b.ts"], readFiles: ["src/a.ts"] },
      firstKeptEntryId: "a1b2c3d4",
      shortSummary: "Fixed the parser",
      summary: "## Goal\nFix the parser.\n",
      tokensBefore: 182_400,
    };
    expect(zCompacted.parse(answer)).toEqual(answer);
  });

  it("take an open answer carrying more than it names, whatever the type of the rest", () => {
    const answer = { cancelled: false, editorText: "redo it", note: 3 };
    expect(zNavigated.safeParse(answer).success).toBe(true);
  });
});

/** The Prompts API (Settings → Roles): its answers and its tagged unions, as overlordd's in-process tests see them. */
describe("the prompts contract", () => {
  const confirm = { revision: 0, roles: ["worker", "reviewer"] };

  it("takes a preview's blast radius with the confirm its write restates", () => {
    const answer = {
      confirm,
      roles: [
        {
          role: "worker",
          ruleDiff: { added: ["house-style"], changed: [], removed: [] },
          textDiff: "--- before\n+++ after\n@@ -1 +1,2 @@\n+Write short.\n",
        },
      ],
      sessions: {
        toldNow: ["Ann"],
        nextDispatch: ["Bob"],
        nextStart: ["Ann", "Bob"],
        paneGone: [],
      },
      problems: [{ kind: "danglingRef", role: "worker", detail: "part `merge` cites rule `gate`" }],
    };
    expect(zBlastRadiusV1.parse(answer)).toEqual(answer);
    expect(
      zBlastRadiusV1.safeParse({ ...answer, problems: [{ ...answer.problems[0], kind: "nope" }] })
        .success,
    ).toBe(false);
  });

  it("takes an assembly's pieces, each source tagged by its kind", () => {
    const answer = {
      exact: "overlordOnly",
      role: "lead",
      text: 'How to read this prompt.\n\n<rule id="session">\nYou are Lead.\n</rule>\n',
      parts: [
        { source: { kind: "overlordFixed" }, text: "How to read this prompt.", editable: null },
        {
          source: { kind: "overlordRule", part: "common", id: "session", origin: "repo" },
          text: '<rule id="session">\nYou are Lead.\n</rule>',
          editable: { part: "common", block: null, rule: "session" },
        },
        {
          source: { kind: "overlordBlock", part: "lead-personality", block: "body" },
          text: "Calm.",
          editable: { part: "lead-personality", block: "body", rule: null },
        },
      ],
    };
    expect(zAssemblyV1.parse(answer)).toEqual(answer);
    expect(
      zAssemblyV1.safeParse({
        ...answer,
        parts: [{ source: { kind: "omp" }, text: "", editable: null }],
      }).success,
    ).toBe(false);
  });

  it("takes a rule with its place, and a write whose rebrief failed, named", () => {
    const rule = {
      id: "house-style",
      part: "merge",
      origin: "workspace",
      template: "Write short, {{ MAIN }}.",
      text: "Write short, Lead.",
      repoTemplate: null,
      edited: true,
      baseMoved: false,
      active: true,
      when: "always",
      examples: [{ kind: "pass", text: "Two lines." }],
      place: { at: "after", rule: "slot-roles" },
    };
    expect(zRuleV1.parse(rule)).toEqual(rule);
    const written = {
      part: "merge",
      revision: 2,
      briefs: {
        changed: true,
        rebriefed: [],
        pending: ["Ann"],
        pane_gone: [],
        version: 4,
        error: "pane p1: gone",
      },
    };
    expect(zPartWrittenV1.parse(written)).toEqual(written);
  });

  it("checks a change to preview by its op", () => {
    expect(zPartChangeV1.safeParse({ op: "fork", role: "worker" }).success).toBe(true);
    expect(zPartChangeV1.safeParse({ op: "editRule", rule: "gate", active: false }).success).toBe(
      true,
    );
    expect(zPartChangeV1.safeParse({ op: "fork", role: "janitor" }).success).toBe(false);
    expect(zPartChangeV1.safeParse({ op: "rename", to: "x" }).success).toBe(false);
  });
});
