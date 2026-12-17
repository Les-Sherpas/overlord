import { sessionCommandsQuery } from "@overlord/api/chat/query";
import type { GetApiSessionsByIdCommandsResponse } from "@overlord/api/client/types.gen";
import { useQuery } from "@tanstack/react-query";
import { matchSorter } from "match-sorter";
import { z } from "zod";
import type { Chip } from "./chips";
import { parseEach } from "./parseEach";
import { BUILTINS, builtinCommands, type SlashToken } from "./slash";
import type { Suggestion } from "./suggestion";

/** How long the agent's command list is trusted before it is read again: it changes when extensions or skills do. */
export const COMMANDS_STALE_MS = 60_000;
const SHOWN = 50;

/** One of the agent's commands (`get_available_commands`): a name without its `/`, as the agent lists it. */
const zCommand = z.looseObject({
  name: z.string(),
  aliases: z.array(z.string()).optional(),
  description: z.string().optional(),
  input: z.looseObject({ hint: z.string().optional() }).optional(),
  /** `skill` for a skill, named `skill:<name>`: the one kind the agent also expands mid-message. */
  source: z.string().optional(),
  subcommands: z.array(z.unknown()).optional(),
});
type Command = z.infer<typeof zCommand>;

/** The agent's commands that fit `zCommand`; one stable function, so the query runs it, and logs misfits, once per read. */
export function agentCommands(data: GetApiSessionsByIdCommandsResponse): Command[] {
  return parseEach(data.commands, zCommand, "commands");
}

/** The chip a chosen command becomes: a skill (`skill:<name>`, or a name the agent lists as a skill), else a command. */
function chipOf(c: Command): Chip {
  if (c.source === "skill") {
    const name = c.name.startsWith("skill:") ? c.name.slice("skill:".length) : c.name;
    return { command: c.name, kind: "skill", name };
  }
  return { kind: "command", name: c.name };
}

function suggestion(c: Command): Suggestion {
  const aliases = (c.aliases ?? []).map((a) => `/${a}`).join(" ");
  const detail = [c.input?.hint, aliases === "" ? undefined : `(${aliases})`, c.description]
    .filter((part): part is string => part !== undefined && part !== "")
    .join(" · ");
  return {
    chip: chipOf(c),
    insert: `/${c.name} `,
    key: c.name,
    label: `/${c.name}`,
    runs: c.input === undefined && (c.subcommands ?? []).length === 0,
    ...(detail === "" ? {} : { detail }),
  };
}

/** A skill mid-message: the rest of the message is its arguments, and it never sends on its own. */
function inlineSuggestion(c: Command): Suggestion {
  return {
    chip: chipOf(c),
    insert: `/${c.name} `,
    key: c.name,
    label: `/${c.name}`,
    ...(c.description === undefined || c.description === "" ? {} : { detail: c.description }),
  };
}

/**
 * The slash menu's rows for the command typed so far (`token`; null when no command is being typed): the agent's commands
 * from `GET /api/sessions/{id}/commands`, ranked by name and aliases. An inline token offers the agent's skills alone, the only
 * commands the agent expands past a message's start.
 */
export function useSlashMenu(
  session: string,
  project: string,
  token: SlashToken | null,
  enabled: boolean,
): readonly Suggestion[] {
  const read = { path: { id: session }, query: { project } };
  const commands = useQuery({
    enabled: enabled && token !== null,
    ...sessionCommandsQuery(read),
    select: agentCommands,
    staleTime: COMMANDS_STALE_MS,
  });
  if (token === null) {
    return [];
  }
  // The page's own commands (`slash.ts`) show first, at once, so they are found without being known; the agent's own
  // commands join them once read.
  const all: Command[] = token.inline
    ? (commands.data ?? []).filter((c) => c.source === "skill")
    : [
        ...builtinCommands(),
        ...(commands.data ?? []).filter((c) => !BUILTINS.some((b) => b.name === c.name)),
      ];
  // Ranked by name, then by alias; letters in order anywhere in either still match (`cmt` finds `commit`).
  const ranked =
    token.query === ""
      ? all
      : matchSorter(all, token.query, { keys: ["name", (c) => c.aliases ?? []] });
  return ranked.slice(0, SHOWN).map(token.inline ? inlineSuggestion : suggestion);
}
