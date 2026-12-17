import type { PromptBlock } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  blockPieces,
  generatedNote,
  groupsOf,
  problemText,
  promptRoleOf,
  promptSize,
  rolePromptView,
  sessionPromptView,
  shownPieces,
  toolPiece,
} from "./finalPrompt";

const text = "Base.\n\nAGENTS one.\n\nBrief.";
const block: PromptBlock = {
  spans: [
    { end: text.length, kind: "base", label: "base", start: 0 },
    { end: 20, kind: "project-context", label: "project context", start: 7 },
    {
      end: 18,
      kind: "instruction-files",
      label: "AGENTS.md",
      path: "/repo/AGENTS.md",
      start: 7,
    },
    {
      end: text.length,
      kind: "overlord-brief",
      label: "session prompt file",
      path: "/b.md",
      start: 20,
    },
  ],
  text,
};

describe("a live prompt's pieces", () => {
  it("labels each run by its innermost span and leaves the white space between sources out", () => {
    expect(blockPieces(block, 0)).toEqual([
      { detail: null, group: "omp", key: "0:0", label: "omp · base prompt", text: "Base.\n\n" },
      {
        detail: "/repo/AGENTS.md",
        group: "repo",
        key: "0:7",
        label: "repo · context file · AGENTS.md",
        text: "AGENTS one.",
      },
      {
        detail: "/b.md",
        group: "overlord",
        key: "0:20",
        label: "overlord · session prompt file",
        text: "Brief.",
      },
    ]);
  });

  it("gives two spans over the same range to the later, the inner one", () => {
    const same: PromptBlock = {
      spans: [
        { end: 3, kind: "base", label: "base", start: 0 },
        { end: 3, kind: "skills", label: "tidy", start: 0 },
      ],
      text: "abc",
    };
    expect(blockPieces(same, 2).map((p) => [p.key, p.label])).toEqual([
      ["2:0", "skills · catalog · 1 skill"],
    ]);
  });

  it("cuts on UTF-16 offsets, as omp counts them", () => {
    const emoji: PromptBlock = {
      spans: [
        { end: 5, kind: "base", label: "base", start: 0 },
        { end: 5, kind: "rules", label: "house", start: 3 },
      ],
      text: "🙂 ab",
    };
    expect(blockPieces(emoji, 0).map((p) => p.text)).toEqual(["🙂 ", "ab"]);
  });

  it("joins the blocks for Copy, keeps the tools apart and says each problem", () => {
    const view = sessionPromptView({
      blocks: [
        block,
        {
          spans: [{ end: 4, kind: "memory-recall", label: "memory recall", start: 0 }],
          text: "Mem.",
        },
      ],
      labelledBy: "overlord",
      problems: [{ kind: "mcpInstructionsNotFound", server: "overlord" }],
      tools: [{ description: "Read.", name: "read", origin: "builtin", parameters: {} }],
    });
    expect(view.text).toBe(`${text}\n\nMem.`);
    expect(view.labelledByOmp).toBe(false);
    expect(view.pieces.map((p) => p.key)).toEqual(["0:0", "0:7", "0:20", "1:0"]);
    expect(view.tools.map((p) => p.text)).toEqual(["read: Read."]);
    expect(view.problems).toEqual([
      "Overlord's MCP instructions are not in the prompt: the overlord server did not connect.",
    ]);
  });
});

describe("a tool", () => {
  it("is Overlord's when its MCP server is, else one of the tools", () => {
    const verb = toolPiece({
      description: "Add a note.",
      mcpServer: "overlord",
      name: "mcp__overlord_subject_note",
      origin: "mcp",
      parameters: {},
    });
    expect([verb.group, verb.label]).toEqual(["overlord", "tool · MCP · overlord"]);
    const builtin = toolPiece({
      description: "Run.",
      name: "bash",
      origin: "unknown",
      parameters: {},
    });
    expect([builtin.group, builtin.label]).toEqual(["tools", "tool · origin not labelled"]);
  });
});

describe("a problem", () => {
  it("names the file and the line of an @ import", () => {
    expect(problemText({ kind: "briefAtImport", line: 4, path: "/b.md", token: "@style.md" })).toBe(
      "/b.md:4 holds @style.md, which omp replaces with that file's text.",
    );
    expect(problemText({ detail: "schema 2", kind: "sourcesUnreadable" })).toContain("schema 2");
    expect(problemText({ kind: "briefNotVerbatim", path: "/b.md" })).toContain("/b.md");
  });
});

describe("a role's preview", () => {
  it("labels each piece by its part, block or rule, a workspace rule as yours and Overlord's own as generated", () => {
    const view = rolePromptView({
      exact: "overlordOnly",
      parts: [
        {
          editable: null,
          generated: "mcpInstructions",
          source: { kind: "overlordMcpInstructions", server: "overlord" },
          text: "Your verbs.",
        },
        {
          editable: null,
          generated: "tools",
          source: { kind: "overlordTool", name: "subject_note", server: "overlord" },
          text: "Add a note.",
        },
        { editable: null, generated: "fixed", source: { kind: "overlordFixed" }, text: "Read." },
        {
          editable: { block: "body", part: "lead-personality", rule: null },
          generated: null,
          source: { block: "body", kind: "overlordBlock", part: "lead-personality" },
          text: "Calm.",
        },
        {
          editable: { block: null, part: "worker", rule: "style" },
          generated: null,
          source: { id: "style", kind: "overlordRule", origin: "workspace", part: "worker" },
          text: "Short.",
        },
        {
          editable: { block: null, part: "worker", rule: "ask" },
          generated: null,
          source: { id: "ask", kind: "overlordRule", origin: "repo", part: "worker" },
          text: "Never ask.",
        },
        {
          editable: null,
          generated: "peers",
          source: { id: "peers", kind: "overlordRule", origin: "repo", part: "worker" },
          text: "You are Session.",
        },
      ],
      role: "worker",
      text: "Read.\n\nCalm.\n\nShort.\n\nNever ask.\n\nYou are Session.",
    });
    expect(view.pieces.map((p) => [p.label, p.detail])).toEqual([
      ["overlord · MCP instructions", generatedNote()],
      ["overlord · fixed", generatedNote()],
      ["overlord · lead-personality · text", null],
      ["overlord · worker · style", "yours"],
      ["overlord · worker · ask", null],
      ["overlord · worker · peers", generatedNote()],
    ]);
    expect(view.tools.map((p) => [p.label, p.detail, p.text])).toEqual([
      ["tool · MCP · overlord", null, "subject_note: Add a note."],
    ]);
    expect(new Set([...view.pieces, ...view.tools].map((p) => p.key)).size).toBe(7);
    expect(view.text).toBe("Read.\n\nCalm.\n\nShort.\n\nNever ask.\n\nYou are Session.");
  });

  it("is a worker's for a session with no profile", () => {
    expect(promptRoleOf(null)).toBe("worker");
    expect(promptRoleOf("reviewer")).toBe("reviewer");
  });
});

describe("the Show filter", () => {
  it("offers the groups present, in its own order, and keeps only the shown ones", () => {
    const pieces = blockPieces(block, 0);
    expect(groupsOf(pieces)).toEqual(["omp", "repo", "overlord"]);
    expect(shownPieces(pieces, new Set(["repo"])).map((p) => p.key)).toEqual(["0:7"]);
  });
});

describe("a prompt's size", () => {
  it("counts lines and UTF-8 bytes", () => {
    expect(promptSize("")).toEqual({ bytes: 0, lines: 0 });
    expect(promptSize("a\né\n🙂")).toEqual({ bytes: 1 + 1 + 2 + 1 + 4, lines: 3 });
  });
});
