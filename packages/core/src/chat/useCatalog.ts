import { sessionCommandsQuery } from "@overlord/api/chat/query";
import type { GetApiSessionsByIdCommandsResponse } from "@overlord/api/client/types.gen";
import { useQuery } from "@tanstack/react-query";
import type { Catalog } from "./chips";
import { agentCommands, COMMANDS_STALE_MS } from "./SlashMenu";
import { builtinCommands } from "./slash";

/** The agent's commands as chips look them up: skills by name (without `skill:`), the rest by name and alias. */
function catalogOf(data: GetApiSessionsByIdCommandsResponse): Catalog {
  const skills = new Map<string, string>();
  const bare = new Set<string>();
  const named = new Map<string, string>(builtinCommands().map((b) => [b.name, b.description]));
  for (const c of agentCommands(data)) {
    const about = c.description ?? "";
    if (c.source === "skill") {
      if (c.name.startsWith("skill:")) {
        skills.set(c.name.slice("skill:".length), about);
      } else {
        skills.set(c.name, about);
        bare.add(c.name);
      }
    } else {
      for (const name of [c.name, ...(c.aliases ?? [])]) {
        named.set(name, about);
      }
    }
  }
  return { bare, commands: named, skills };
}

/**
 * The session's commands and skills, for chips to name and describe: the slash menu's own read
 * (`GET /api/sessions/{id}/commands`), shared with it. Null until read, when it fails, or while not `enabled`; a chip
 * then neither describes its skill nor says it is missing.
 */
export function useCatalog(session: string, project: string, enabled: boolean): Catalog | null {
  const commands = useQuery({
    enabled,
    ...sessionCommandsQuery({ path: { id: session }, query: { project } }),
    select: catalogOf,
    staleTime: COMMANDS_STALE_MS,
  });
  return commands.data ?? null;
}
