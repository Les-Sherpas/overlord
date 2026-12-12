/**
 * Invented prompts for the Final prompt views' stories and tests: a live session `Quill-7c1e` of workspace Copper Field
 * in the repo `/home/ada/src/inkwell`, and the worker role's assembly. Every name, path and text is made up.
 */

import type {
  AssemblyV1,
  PromptBlock,
  PromptSpan,
  SessionStatus,
  SessionSystemPrompt,
  SpanKind,
} from "@overlord/api/client/types.gen";

export const SAMPLE_SESSION = "Quill-7c1e";

/** A labelled run: its own text, or its children's one after the other. */
type Run = {
  readonly kind: SpanKind;
  readonly label: string;
  readonly path?: string;
  readonly text?: string;
  readonly children?: readonly Run[];
};

/** `root` as a block: its text, and one span per run, outer before inner as omp sorts them. */
function blockOf(root: Run): PromptBlock {
  const spans: PromptSpan[] = [];
  let text = "";
  const walk = (run: Run) => {
    const at = spans.length;
    const start = text.length;
    spans.push({ end: start, kind: run.kind, label: run.label, start });
    if (run.children === undefined) {
      text += run.text ?? "";
    } else {
      run.children.forEach(walk);
    }
    spans[at] = {
      end: text.length,
      kind: run.kind,
      label: run.label,
      ...(run.path === undefined ? {} : { path: run.path }),
      start,
    };
  };
  walk(root);
  return { spans, text };
}

const BRIEF = [
  "How to read this prompt. omp's instructions come first; what follows is overlord's, in layers.",
  "",
  '<rule id="session">',
  "You are Quill-7c1e, a session of workspace `Copper Field`, run by overlord for Ada. The main session is Lark.",
  "</rule>",
  "",
  '<rule id="ask">',
  "Never ask the user anything: decide every reversible choice inside your task yourself and note it.",
  "</rule>",
  "",
  '<rule id="gate">',
  "Your gate is local, green on the head you push: format, lint, typecheck and tests.",
  "</rule>",
].join("\n");

const BASE = Array.from(
  { length: 30 },
  (_, i) => `- Rule ${i + 1} of the base prompt: keep the change small and verified.`,
).join("\n");

const BLOCK: Run = {
  children: [
    { kind: "base", label: "base", text: `# Engineering\n${BASE}\n\n` },
    {
      children: [
        {
          kind: "skills",
          label: "release-notes",
          text: "- release-notes: drafts the notes of a release.\n",
        },
        {
          kind: "skills",
          label: "tidy-imports",
          text: "- tidy-imports: sorts and prunes imports.\n",
        },
      ],
      kind: "base",
      label: "skills catalog",
    },
    { kind: "project-context", label: "project context", text: "\n<project-context>\n" },
    {
      kind: "instruction-files",
      label: "AGENTS.md",
      path: "/home/ada/src/inkwell/AGENTS.md",
      text: "# Inkwell\nEvery change ships with its unit tests. No network in a test.\n",
    },
    {
      kind: "project-context",
      label: "project context",
      text: "</project-context>\n\n## MCP Server Instructions\n",
    },
    {
      kind: "mcp-instructions",
      label: "acme-docs",
      text: "### acme-docs\nSearch the Acme handbook before answering a question about it.\n",
    },
    {
      kind: "overlord-mcp-instructions",
      label: "overlord",
      text: "### overlord\nThese tools are your overlord verbs: your ticket's notes, title, waits and close.\n",
    },
    { kind: "base", label: "user instructions", text: "\n## User Instructions\n" },
    {
      kind: "overlord-brief",
      label: "overlord session prompt",
      path: "/home/ada/.local/state/overlord/briefs/copper-field/Quill-7c1e.md",
      text: BRIEF,
    },
  ],
  kind: "base",
  label: "base",
};

export const SAMPLE_PROMPT: SessionSystemPrompt = {
  blocks: [blockOf(BLOCK)],
  labelledBy: "omp",
  problems: [],
  tools: [
    { description: "Read a file or a directory.", name: "read", origin: "builtin", parameters: {} },
    { description: "Run a shell command.", name: "bash", origin: "builtin", parameters: {} },
    {
      description: "Add a milestone note to your ticket's record.",
      mcpServer: "overlord",
      name: "mcp__overlord_subject_note",
      origin: "mcp",
      parameters: {},
    },
    {
      description: "Search the Acme handbook.",
      mcpServer: "acme-docs",
      name: "mcp__acme_docs_search",
      origin: "mcp",
      parameters: {},
    },
  ],
};

/** The same session read from an omp that sends no labels: Overlord's texts alone are labelled. */
export const SAMPLE_PROMPT_UNLABELLED: SessionSystemPrompt = {
  ...SAMPLE_PROMPT,
  blocks: [
    blockOf({
      children: [
        {
          kind: "unlabelled",
          label: "omp",
          text: `# Engineering\n${BASE}\n\n## User Instructions\n`,
        },
        {
          kind: "overlord-brief",
          label: "overlord session prompt",
          path: "/home/ada/.local/state/overlord/briefs/copper-field/Quill-7c1e.md",
          text: BRIEF,
        },
      ],
      kind: "unlabelled",
      label: "omp",
    }),
  ],
  labelledBy: "overlord",
  problems: [
    {
      line: 4,
      path: "/home/ada/.local/state/overlord/briefs/copper-field/Quill-7c1e.md",
      token: "@notes/style.md",
      kind: "briefAtImport",
    },
  ],
  tools: SAMPLE_PROMPT.tools.map((tool) => ({ ...tool, origin: "unknown" })),
};

export const SAMPLE_STATUS: SessionStatus = {
  asks: [],
  compacting: false,
  context: null,
  main: false,
  profile: "worker",
  ready: true,
  running: true,
  session: SAMPLE_SESSION,
  session_file: null,
  workspace: "Copper Field",
  working: false,
};

export const SAMPLE_ASSEMBLY: AssemblyV1 = {
  exact: "overlordOnly",
  parts: [
    {
      editable: null,
      generated: "mcpInstructions",
      source: { kind: "overlordMcpInstructions", server: "overlord" },
      text: "These tools are your overlord verbs: your ticket's notes, title, waits and close, your merge slot.",
    },
    {
      editable: null,
      generated: "tools",
      source: { kind: "overlordTool", name: "subject_note", server: "overlord" },
      text: "Add a milestone note to your ticket's record.",
    },
    {
      editable: null,
      generated: "tools",
      source: { kind: "overlordTool", name: "merge_order", server: "overlord" },
      text: "Order a merge slot as soon as you know your ticket will open a pull request.",
    },
    {
      editable: null,
      generated: "fixed",
      source: { kind: "overlordFixed" },
      text: "How to read this prompt. omp's instructions come first; what follows is overlord's, in layers.",
    },
    {
      editable: { block: null, part: "common", rule: "session" },
      generated: null,
      source: { id: "session", kind: "overlordRule", origin: "repo", part: "common" },
      text: '<rule id="session">\nYou are Session, a session of workspace `Copper Field`, run by overlord for Ada.\n</rule>',
    },
    {
      editable: { block: "header", part: "merge", rule: null },
      generated: null,
      source: { block: "header", kind: "overlordBlock", part: "merge" },
      text: "A pull request merges only through a merge slot.",
    },
    {
      editable: { block: null, part: "worker", rule: "ask" },
      generated: null,
      source: { id: "ask", kind: "overlordRule", origin: "repo", part: "worker" },
      text: '<rule id="ask">\nNever ask the user anything: decide every reversible choice yourself.\n</rule>',
    },
    {
      editable: null,
      generated: "peers",
      source: { id: "peers", kind: "overlordRule", origin: "repo", part: "worker" },
      text: '<rule id="peers">\nThe other sessions are omp agents like you. You are Session. Never take another name.\n</rule>',
    },
    {
      editable: { block: null, part: "worker", rule: "house-style" },
      generated: null,
      source: { id: "house-style", kind: "overlordRule", origin: "workspace", part: "worker" },
      text: '<rule id="house-style">\nWrite short sentences.\n</rule>',
    },
    {
      editable: { block: "footer", part: "worker", rule: null },
      generated: null,
      source: { block: "footer", kind: "overlordBlock", part: "worker" },
      text: "A task reaches you as a prompt: start it.",
    },
  ],
  role: "worker",
  text: 'How to read this prompt. omp\'s instructions come first; what follows is overlord\'s, in layers.\n\n<rule id="session">\nYou are Session, a session of workspace `Copper Field`, run by overlord for Ada.\n</rule>\n\nA pull request merges only through a merge slot.\n\n<rule id="ask">\nNever ask the user anything: decide every reversible choice yourself.\n</rule>\n\n<rule id="peers">\nThe other sessions are omp agents like you. You are Session. Never take another name.\n</rule>\n\n<rule id="house-style">\nWrite short sentences.\n</rule>\n\nA task reaches you as a prompt: start it.\n',
};
