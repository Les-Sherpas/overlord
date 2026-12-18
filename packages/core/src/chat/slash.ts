/**
 * The composer's text commands: `/` at the start of the text names a command, `/skill:<name>` starting a later word
 * names a skill the agent expands there, `@` starting a word names a file, `$` starting a word names a ticket, `%` starting a word names a dashboard item to cite. The page runs
 * its built-ins itself; the agent expands every other command from the prompt text.
 */

import type { RefRange } from "./chips";

/**
 * The commands the page handles, as its slash menu lists them, first: `/new`, `/model [query]`, `/tree`,
 * `/compact [instructions]`, `/login [provider]`, `/logout`.
 */
export const BUILTINS = [
  { description: "Start a new conversation", name: "new" },
  { description: "Change the model", name: "model" },
  { description: "Go back to an earlier message", name: "tree" },
  {
    description: "Summarise the conversation so far to free up room",
    input: { hint: "[what to keep]" },
    name: "compact",
  },
  {
    description: "Log in to a model provider, in a terminal running omp login",
    input: { hint: "[provider]" },
    name: "login",
  },
  { description: "Log out of a model provider, in a terminal running omp", name: "logout" },
] as const satisfies readonly {
  readonly description: string;
  readonly input?: { readonly hint: string };
  readonly name: string;
}[];
export type Builtin = (typeof BUILTINS)[number]["name"];

type Slash = { readonly command: Builtin; readonly args: string } | { readonly prompt: string };

function isBuiltin(name: string): name is Builtin {
  return BUILTINS.some((b) => b.name === name);
}

/** A built-in command with its arguments, or the text to send as the prompt. */
export function parseSlash(text: string): Slash {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/u.exec(text.trim());
  const name = match?.[1] ?? "";
  return isBuiltin(name)
    ? { args: (match?.[2] ?? "").trim(), command: name }
    : { prompt: text.trim() };
}

/**
 * A `/` word being typed: where its `/` is and what follows it up to the caret. `inline` when it is not the text's
 * first word: there the agent expands only a skill (`/skill:<name>`), so that is all it completes to.
 */
export type SlashToken = {
  readonly start: number;
  readonly query: string;
  readonly inline: boolean;
};

/** The agent's inline skill word (`skill-tokens.ts`): `/skill:<name>` starting a word and ending one. */
const INLINE_SKILL = /(^|\s)\/skill:[^\s/]+(?:\/[^\s/]+)?(?=\s|$)/u;

/**
 * Whether the agent would expand a skill word starting at `start` (`N_` in its `skill-command.ts`): not in a message that
 * opens on a command or on shell input (`!`, `$ `), and only the first inline skill of a message. `refs`: the
 * composer's chips, whose labels stand for a leading command or an earlier skill.
 */
function expandsInline(text: string, start: number, refs: readonly RefRange[]): boolean {
  const opens = refs.some((r) => r.start === 0 && r.chip.kind !== "task" && r.chip.kind !== "file");
  if (opens || refs.some((r) => r.chip.kind === "skill" && r.end <= start)) {
    return false;
  }
  const head = text.trimStart();
  if (head.startsWith("/") || head.startsWith("!") || /^\$\$?(?:\s|$)/u.test(head)) {
    return false;
  }
  return !INLINE_SKILL.test(text.slice(0, start));
}

/**
 * The command typed so far at the caret: the text's first word when it starts with `/`, or a later word starting with
 * `/` after a space or a new line where the agent would expand a skill; else null. A `/` inside a word (`a/b`, a link) or in
 * code is none.
 */
export function slashToken(
  text: string,
  caret: number,
  refs: readonly RefRange[] = [],
): SlashToken | null {
  const before = text.slice(0, caret);
  const leading = /^\/(\S*)$/u.exec(before);
  if (leading !== null) {
    return { inline: false, query: leading[1] ?? "", start: 0 };
  }
  const match = /\s\/(\S*)$/u.exec(before);
  if (match === null) {
    return null;
  }
  const query = match[1] ?? "";
  const start = caret - query.length - 1;
  return inCode(text, start) || !expandsInline(text, start, refs)
    ? null
    : { inline: true, query, start };
}

/** The path typed so far after an `@` that starts the word under the caret, and where that `@` is; else null. */
export function mentionToken(text: string, caret: number): { start: number; query: string } | null {
  const match = /(^|\s)@(\S*)$/u.exec(text.slice(0, caret));
  if (match === null) {
    return null;
  }
  const query = match[2] ?? "";
  return { query, start: caret - query.length - 1 };
}

/**
 * The dashboard item typed so far after a `%` that starts the word under the caret, and where that `%` is; else null. A
 * `%` inside a word (`50%`) or inside code is not one.
 */
export function itemToken(text: string, caret: number): { start: number; query: string } | null {
  const match = /(^|\s)%([^\s%]*)$/u.exec(text.slice(0, caret));
  if (match === null) {
    return null;
  }
  const query = match[2] ?? "";
  const start = caret - query.length - 1;
  return inCode(text, start) ? null : { query, start };
}

/** Whether `caret` sits in code: an open ``` fence before it, or an odd count of backticks earlier on its line. */
export function inCode(text: string, caret: number): boolean {
  const before = text.slice(0, caret);
  if ((before.match(/```/gu)?.length ?? 0) % 2 === 1) {
    return true;
  }
  const line = before.slice(before.lastIndexOf("\n") + 1).replaceAll("```", "");
  return (line.match(/`/gu)?.length ?? 0) % 2 === 1;
}

/**
 * The ticket typed so far after a `$` that starts the word under the caret, and where that `$` is; else null. A `$`
 * inside a word (`a$b`) or inside code (`` `$HOME` ``) is not one.
 */
export function taskToken(text: string, caret: number): { start: number; query: string } | null {
  const match = /(^|\s)\$([^\s$]*)$/u.exec(text.slice(0, caret));
  if (match === null) {
    return null;
  }
  const query = match[2] ?? "";
  const start = caret - query.length - 1;
  return inCode(text, start) ? null : { query, start };
}
