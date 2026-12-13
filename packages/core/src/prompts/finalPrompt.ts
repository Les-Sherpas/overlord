/**
 * The Final prompt views' logic: a live session's labelled system prompt (`GET /api/sessions/{id}/system-prompt`) and a
 * role's assembled Overlord prompt (`GET /api/roles/{role}/assembly`), each cut into pieces in reading order, every
 * piece named by its source. The views draw `PromptPiece`s and know nothing of spans or sources.
 */

import type {
  AssemblyV1,
  GeneratedV1,
  PartTextV1,
  Profile,
  PromptBlock,
  PromptProblem,
  PromptSpan,
  PromptTool,
  SessionSystemPrompt,
  SpanKind,
  ToolOrigin,
} from "@overlord/api/client/types.gen";
import { useCallback, useMemo, useState } from "react";

/** Who wrote a piece, the Show filter's chips: omp's own text, the repo's context files, the skill catalog, MCP servers' text, the tools, Overlord's. */
export type SourceGroup = "omp" | "repo" | "skills" | "mcp" | "tools" | "overlord";

export const SOURCE_GROUPS: readonly SourceGroup[] = [
  "omp",
  "repo",
  "skills",
  "mcp",
  "tools",
  "overlord",
];

/** One labelled run of prompt text. */
export type PromptPiece = {
  /** Unique within its prompt. */
  readonly key: string;
  readonly group: SourceGroup;
  /** Its source in words, `<group> · <what>[ · <name>]`, e.g. `repo · context file · AGENTS.md`. */
  readonly label: string;
  /** A fact beside the label: the file it came from, or whose rule it is; null when there is none. */
  readonly detail: string | null;
  readonly text: string;
};

const KIND: Record<SpanKind, { readonly group: SourceGroup; readonly words: string }> = {
  "append-prompt": { group: "omp", words: "appended prompt" },
  "at-import": { group: "omp", words: "@ import" },
  "auto-learn": { group: "omp", words: "auto-learn" },
  base: { group: "omp", words: "base prompt" },
  "custom-prompt": { group: "omp", words: "custom prompt" },
  "eval-prelude": { group: "omp", words: "eval prelude" },
  extension: { group: "omp", words: "extension" },
  "instruction-files": { group: "repo", words: "context file" },
  "mcp-instructions": { group: "mcp", words: "server instructions" },
  "mcp-tool-routes": { group: "mcp", words: "tool commands" },
  "memory-instructions": { group: "omp", words: "memory instructions" },
  "memory-recall": { group: "omp", words: "memory recall" },
  "overlord-brief": { group: "overlord", words: "session prompt file" },
  "overlord-mcp-instructions": { group: "overlord", words: "MCP instructions" },
  "project-context": { group: "omp", words: "project context" },
  rules: { group: "omp", words: "rule" },
  sdk: { group: "omp", words: "SDK prompt" },
  skills: { group: "skills", words: "skill" },
  template: { group: "omp", words: "prompt template" },
  "tool-commands": { group: "tools", words: "tool commands" },
  "tool-inventory": { group: "tools", words: "tool inventory" },
  unattributed: { group: "omp", words: "unattributed" },
  unlabelled: { group: "omp", words: "not labelled" },
};

/** Overlord's own kinds: their label repeats what the kind already names (the server, "overlord session prompt", "omp"). */
const NAMED_BY_KIND: Partial<Record<SpanKind, true>> = {
  "overlord-brief": true,
  "overlord-mcp-instructions": true,
  unlabelled: true,
};

/**
 * A span's source in words: its kind's, and its own label when that names something more. A label that is the span's
 * file path is cut to the file's name: the full path is the piece's detail.
 */
function spanLabel(span: PromptSpan): string {
  const { group, words } = KIND[span.kind];
  const label = span.label.trim();
  const name = label === span.path ? (label.split("/").at(-1) ?? label) : label;
  return NAMED_BY_KIND[span.kind] || name === "" || name === span.kind || name === words
    ? `${group} · ${words}`
    : `${group} · ${words} · ${name}`;
}

/** The runs of `block` cut where its innermost span changes, each with that span's index; -1 where no span holds it. */
function runsOf(block: PromptBlock): { span: number; start: number; end: number }[] {
  const length = block.text.length;
  const cuts = new Set<number>([0, length]);
  for (const span of block.spans) {
    cuts.add(Math.min(Math.max(span.start, 0), length));
    cuts.add(Math.min(Math.max(span.end, 0), length));
  }
  const bounds = [...cuts].sort((a, b) => a - b);
  const runs: { span: number; start: number; end: number }[] = [];
  for (let i = 0; i + 1 < bounds.length; i++) {
    const start = bounds[i] as number;
    const end = bounds[i + 1] as number;
    const span = block.spans.findLastIndex((s) => s.start <= start && s.end >= end);
    const last = runs.at(-1);
    if (last !== undefined && last.span === span) {
      last.end = end;
    } else {
      runs.push({ end, span, start });
    }
  }
  return runs;
}

/**
 * Block `block`'s pieces, cut where its innermost span changes: spans are sorted outer before inner, and of two equal
 * ranges the later is inner, so the last span holding a run labels it. Runs of white space alone are left out: they
 * are the joins between sources, and the copy of the prompt keeps them. The skill catalog's lines, one span each,
 * make one piece.
 */
export function blockPieces(block: PromptBlock, index: number): PromptPiece[] {
  const runs = runsOf(block).filter(
    (run) => run.span !== -1 && block.text.slice(run.start, run.end).trim() !== "",
  );
  const pieces: PromptPiece[] = [];
  let skills: { start: number; end: number; count: number } | null = null;
  const flushSkills = () => {
    if (skills !== null) {
      pieces.push({
        detail: null,
        group: "skills",
        key: `${index}:${skills.start}`,
        label: `skills · catalog · ${skills.count} ${skills.count === 1 ? "skill" : "skills"}`,
        text: block.text.slice(skills.start, skills.end),
      });
      skills = null;
    }
  };
  for (const run of runs) {
    const span = block.spans[run.span] as PromptSpan;
    if (span.kind === "skills") {
      skills =
        skills === null
          ? { count: 1, end: run.end, start: run.start }
          : { count: skills.count + 1, end: run.end, start: skills.start };
      continue;
    }
    flushSkills();
    pieces.push({
      detail: span.path ?? null,
      group: KIND[span.kind].group,
      key: `${index}:${run.start}`,
      label: spanLabel(span),
      text: block.text.slice(run.start, run.end),
    });
  }
  flushSkills();
  return pieces;
}

const ORIGIN: Record<ToolOrigin, string> = {
  builtin: "built-in",
  extension: "extension",
  mcp: "MCP",
  sdk: "SDK",
  unknown: "origin not labelled",
};

/** One tool the model is offered, as a piece: its origin as the source, its name and description as the text. */
export function toolPiece(tool: PromptTool): PromptPiece {
  const server = tool.mcpServer == null ? "" : ` · ${tool.mcpServer}`;
  return {
    detail: tool.path ?? null,
    group: tool.mcpServer === "overlord" ? "overlord" : "tools",
    key: `tool:${tool.name}`,
    label: `tool · ${ORIGIN[tool.origin]}${server}`,
    text: `${tool.name}: ${tool.description}`,
  };
}

/** What keeps a live prompt's labels from being the whole truth, in words. */
export function problemText(problem: PromptProblem): string {
  switch (problem.kind) {
    case "sourcesUnreadable":
      return `omp's own labels could not be read (${problem.detail}): only Overlord's texts are labelled.`;
    case "briefNotVerbatim":
      return `The session prompt file ${problem.path} is not in the prompt as written: it changed since the session read it, or it is gone.`;
    case "briefAtImport":
      return `${problem.path}:${problem.line} holds ${problem.token}, which omp replaces with that file's text.`;
    case "mcpInstructionsNotFound":
      return `Overlord's MCP instructions are not in the prompt: the ${problem.server} server did not connect.`;
  }
}

/** A live session's prompt as the view draws it. */
export type SessionPromptView = {
  /** The system prompt's pieces, block after block. */
  readonly pieces: readonly PromptPiece[];
  /** The tools the model is offered, in omp's order. */
  readonly tools: readonly PromptPiece[];
  readonly problems: readonly string[];
  /** omp labelled its own blocks; false when only Overlord's texts carry labels. */
  readonly labelledByOmp: boolean;
  /** The system prompt's blocks joined by a blank line: what Copy puts on the clipboard. */
  readonly text: string;
};

export function sessionPromptView(prompt: SessionSystemPrompt): SessionPromptView {
  return {
    labelledByOmp: prompt.labelledBy === "omp",
    pieces: prompt.blocks.flatMap(blockPieces),
    problems: prompt.problems.map(problemText),
    text: prompt.blocks.map((block) => block.text).join("\n\n"),
    tools: prompt.tools.map(toolPiece),
  };
}

const BLOCK_WORDS = { body: "text", footer: "footer", header: "header" } as const;

/** The detail of a piece Overlord writes, which no setting edits. */
export const GENERATED = "generated by Overlord";

/** One piece of a role's assembly, labelled by the part, block, rule or server text it comes from. */
export function rolePiece(part: PartTextV1, index: number): PromptPiece {
  const key = `${index}`;
  const source = part.source;
  const generated = part.generated === null ? null : GENERATED;
  switch (source.kind) {
    case "overlordFixed":
      return {
        detail: GENERATED,
        group: "overlord",
        key,
        label: "overlord · fixed",
        text: part.text,
      };
    case "overlordBlock":
      return {
        detail: generated,
        group: "overlord",
        key,
        label: `overlord · ${source.part} · ${BLOCK_WORDS[source.block]}`,
        text: part.text,
      };
    case "overlordRule":
      return {
        detail: generated ?? (source.origin === "workspace" ? "yours" : null),
        group: "overlord",
        key,
        label: `overlord · ${source.part} · ${source.id}`,
        text: part.text,
      };
    case "overlordMcpInstructions":
      return {
        detail: GENERATED,
        group: "overlord",
        key,
        label: "overlord · MCP instructions",
        text: part.text,
      };
    case "overlordTool":
      return {
        // The Tools layer that folds them says they are generated: each row would only repeat it.
        detail: null,
        group: "overlord",
        key,
        label: `tool · MCP · ${source.server}`,
        text: `${source.name}: ${part.text}`,
      };
  }
}

/** A role's assembled prompt as the view draws it. */
export type RolePromptView = {
  readonly role: Profile;
  /** Overlord's MCP instructions, then the prompt file's pieces, in reading order. */
  readonly pieces: readonly PromptPiece[];
  /** The Overlord tools the role is offered, folded under one line as a live session's are. */
  readonly tools: readonly PromptPiece[];
  /** The whole prompt file: what Copy puts on the clipboard. */
  readonly text: string;
  /** The key of the first piece of each text Overlord writes, but its tools (the Tools layer holds them). */
  readonly generated: Readonly<Partial<Record<GeneratedV1, string>>>;
};

export function rolePromptView(assembly: AssemblyV1): RolePromptView {
  const all = assembly.parts.map((part, index) => ({ part, piece: rolePiece(part, index) }));
  const pieces = all.filter(({ part }) => part.source.kind !== "overlordTool");
  const generated: Partial<Record<GeneratedV1, string>> = {};
  for (const { part, piece } of pieces) {
    if (part.generated !== null && generated[part.generated] === undefined) {
      generated[part.generated] = piece.key;
    }
  }
  return {
    generated,
    pieces: pieces.map(({ piece }) => piece),
    role: assembly.role,
    text: assembly.text,
    tools: all.filter(({ part }) => part.source.kind === "overlordTool").map(({ piece }) => piece),
  };
}

/** The role whose prompt file a session reads: its profile, a session with none being a worker. */
export function promptRoleOf(profile: Profile | null): Profile {
  return profile ?? "worker";
}

/** The pieces the Show filter keeps. */
export function shownPieces(
  pieces: readonly PromptPiece[],
  shown: ReadonlySet<SourceGroup>,
): readonly PromptPiece[] {
  return pieces.filter((piece) => shown.has(piece.group));
}

/** The groups `pieces` hold, in the filter's order: a chip for a group with nothing in it is left out. */
export function groupsOf(pieces: readonly PromptPiece[]): readonly SourceGroup[] {
  const present = new Set(pieces.map((piece) => piece.group));
  return SOURCE_GROUPS.filter((group) => present.has(group));
}

/** `text`'s size as the header states it: its lines and its UTF-8 bytes. */
export function promptSize(text: string): { readonly lines: number; readonly bytes: number } {
  let bytes = 0;
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0;
    bytes += code < 0x80 ? 1 : code < 0x800 ? 2 : code < 0x10000 ? 3 : 4;
  }
  return { bytes, lines: text === "" ? 0 : text.split("\n").length };
}

/** The Show filter's state and its one action. */
export type ShownGroups = {
  readonly shown: ReadonlySet<SourceGroup>;
  /** Hides `group`, or shows it again. */
  readonly toggle: (group: SourceGroup) => void;
};

/** The Show filter's state: every group shown until the user hides one. */
export function useShownGroups(): ShownGroups {
  const [hidden, setHidden] = useState<ReadonlySet<SourceGroup>>(new Set());
  const toggle = useCallback(
    (group: SourceGroup) =>
      setHidden((was) => {
        const next = new Set(was);
        if (!next.delete(group)) {
          next.add(group);
        }
        return next;
      }),
    [],
  );
  const shown = useMemo(
    () => new Set(SOURCE_GROUPS.filter((group) => !hidden.has(group))),
    [hidden],
  );
  return { shown, toggle };
}
