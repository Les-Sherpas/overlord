import { describe, expect, it } from "vitest";
import {
  zAssemblyV1,
  zBlastRadiusV1,
  zCompacted,
  zNavigated,
  zPartChangeV1,
  zPartWrittenV1,
  zRolesV1,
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
  const confirm = { revision: 0, roles: ["worker", "orchestrator"] };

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

  it("takes an assembly's pieces, each source tagged by its kind, overlord's own marked generated", () => {
    const answer = {
      exact: "overlordOnly",
      role: "worker",
      text: 'How to read this prompt.\n\n<rule id="peers">\nYou are Session.\n</rule>\n',
      parts: [
        {
          source: { kind: "overlordMcpInstructions", server: "overlord" },
          text: "These tools are your overlord verbs.",
          editable: null,
          generated: "mcpInstructions",
        },
        {
          source: { kind: "overlordTool", server: "overlord", name: "subject_note" },
          text: "Add a milestone note to your ticket's record.",
          editable: null,
          generated: "tools",
        },
        {
          source: { kind: "overlordFixed" },
          text: "How to read this prompt.",
          editable: null,
          generated: "fixed",
        },
        {
          source: { kind: "overlordRule", part: "worker", id: "peers", origin: "repo" },
          text: '<rule id="peers">\nYou are Session.\n</rule>',
          editable: null,
          generated: "peers",
        },
        {
          source: { kind: "overlordRule", part: "common", id: "session", origin: "repo" },
          text: '<rule id="session">\nYou are Session.\n</rule>',
          editable: { part: "common", block: null, rule: "session" },
          generated: null,
        },
        {
          source: { kind: "overlordBlock", part: "worker", block: "footer" },
          text: "Start.",
          editable: { part: "worker", block: "footer", rule: null },
          generated: null,
        },
      ],
    };
    expect(zAssemblyV1.parse(answer)).toEqual(answer);
    expect(
      zAssemblyV1.safeParse({
        ...answer,
        parts: [{ source: { kind: "omp" }, text: "", editable: null, generated: null }],
      }).success,
    ).toBe(false);
    expect(
      zAssemblyV1.safeParse({
        ...answer,
        parts: [{ ...answer.parts[0], generated: "omp" }],
      }).success,
    ).toBe(false);
  });

  it("takes a role's stack, a missing part tagged as such, and its generated texts in reading order", () => {
    const answer = {
      roles: [
        {
          role: "worker",
          word: "worker",
          icon: "🛠️",
          stack: [
            {
              state: "present",
              part: "worker",
              title: "Worker",
              position: 1,
              scope: "local",
              kind: "ruled",
              disabledRules: [],
              usedBy: 1,
            },
            { state: "missing", part: "retired-part", position: 2, disabledRules: ["gate"] },
          ],
          stackEdited: true,
          shippedStackMoved: false,
          revision: 0,
          liveSessions: ["Ann"],
          promptError: "no part `retired-part` in /w",
          model: { model: null, effort: "high", startsOn: "mimic/claude-opus-5-5:high" },
          generated: [
            { what: "mcpInstructions", at: { at: "beforeStack" }, size: 1 },
            { what: "tools", at: { at: "beforeStack" }, size: 21 },
          ],
        },
      ],
    };
    expect(zRolesV1.parse(answer)).toEqual(answer);
    const [role] = answer.roles;
    expect(
      zRolesV1.safeParse({
        roles: [{ ...role, stack: [{ part: "retired-part", position: 2, disabledRules: [] }] }],
      }).success,
    ).toBe(false);
    // `inherit` is no effort of omp's: a role following the main session's sends null.
    expect(
      zRolesV1.safeParse({ roles: [{ ...role, model: { ...role?.model, effort: "inherit" } }] })
        .success,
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
      generated: null,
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
