/**
 * The chat lens a `lens_set` call shows: the web's copy of the rule `crates/overlord/src/session_files/transcript.rs`
 * holds for drawing one in place of its tool line. A call that does not pass stays a plain tool line (overlordd refuses it
 * too, so its result is an error that stays).
 */

/** The tool as the main session sees it (through the MCP connector), and as the CLI names it. */
export const LENS_SET_TOOLS: ReadonlySet<string> = new Set(["mcp__overlord_lens_set", "lens_set"]);

/** The `question` tool: its call stays a tool line (a question lives in the Questions panel), its result is not drawn. */
export const QUESTION_TOOLS: ReadonlySet<string> = new Set(["mcp__overlord_question", "question"]);

const MAX_ID = 64;
const MAX_TITLE = 120;
const KEBAB = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u;

/** The lens a chat `lens_set` call sets: its id and its one-line title. */
export type ChatLens = { readonly id: string; readonly title: string };

/** The chat lens `args` set; null for a dashboard lens, a malformed id or title, or arguments still streaming. */
export function chatLensOf(args: Readonly<Record<string, unknown>> | null): ChatLens | null {
  return args === null || args["placement"] !== "chat" ? null : lensOf(args);
}

function lensOf(args: Readonly<Record<string, unknown>>): ChatLens | null {
  const id = args["id"];
  const title = args["title"];
  if (typeof id !== "string" || id.length > MAX_ID || !KEBAB.test(id)) {
    return null;
  }
  if (typeof title !== "string") {
    return null;
  }
  const trimmed = title.trim();
  return trimmed === "" || trimmed.includes("\n") || trimmed.length > MAX_TITLE
    ? null
    : { id, title: trimmed };
}
