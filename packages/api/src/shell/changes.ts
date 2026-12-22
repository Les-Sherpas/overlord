/**
 * What a change stream's topic (`crates/overlord/src/api/topics.rs`) makes stale on this front: the query of the read
 * it follows. A topic this front reads nothing of maps to no query.
 */

import { hashKey, type QueryClient, type QueryKey } from "@tanstack/react-query";
import { agentCountsQuery } from "../agentCounts/query";
import { userApprovalsQuery } from "../approvals/approvals";
import { artifactsKey, frameKey } from "../artifacts/api";
import { chantiersQuery } from "../chantiers/query";
import { messagePinsKey } from "../chat/messagePins";
import { sessionLastRequestQuery, sessionStatusQuery } from "../chat/query";
import { titlesKey } from "../chat/titles";
import { zStreamArtifact, zStreamChanged } from "../client/zod.gen";
import { lensesKey } from "../lenses/query";
import { nodeApprovalsQuery } from "../node/approvals";
import { pluginFramesKey, pluginSettingsKey, pluginsQuery } from "../plugins/query";
import { processesQuery } from "../processes/query";
import { schedulesQuery } from "../schedules";
import { mcpServersQuery } from "../settings/mcpServers";
import { mimicQuery } from "../settings/mimic";
import { skillsQuery } from "../settings/skills";
import { preflightQuery } from "../setup/query";
import { snapshotQuery } from "../snapshot";
import { todosKey } from "../todos";
import { upgradeQuery } from "../upgrade/query";
import { usageStatusQuery } from "../usage/query";
import { sessionsQuery } from "./query";

/** The topics one `changed` event names (`StreamChanged`); none when its data does not fit. */
export function changedTopics(data: string): readonly string[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(data);
  } catch {
    return [];
  }
  const read = zStreamChanged.safeParse(parsed);
  return read.success ? read.data.topics : [];
}

/** The artifact one `artifact` event says was published (`StreamArtifact`); null when its data does not fit. */
export function publishedArtifact(
  data: string,
): { readonly id: string; readonly session: string } | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(data);
  } catch {
    return null;
  }
  const read = zStreamArtifact.safeParse(parsed);
  return read.success ? read.data : null;
}

/**
 * The queries topic `topic` makes stale in workspace `project`. A per-session topic is `status:<session>` or
 * `titles:<session>`, an artifact's `artifact:<id>`, a plugin's `plugin:<id>`: the name follows the first colon, and a session's may hold colons
 * of its own.
 */
export function topicKeys(project: string, topic: string): readonly QueryKey[] {
  const colon = topic.indexOf(":");
  if (colon !== -1) {
    const name = topic.slice(colon + 1);
    switch (topic.slice(0, colon)) {
      case "status":
        // A turn that started or ended sent Mimic requests: the last one is read again.
        return [
          sessionStatusQuery(name, project).queryKey,
          sessionLastRequestQuery(name, project).queryKey,
        ];
      case "titles":
        return [titlesKey(name, project)];
      case "artifact":
        return [frameKey(project, name)];
      case "plugin":
        return [pluginSettingsKey(project, name)];
      case "plugin-dev":
        // A dev folder (`plugins.dev_dirs`) changed: its frames load again, and its manifest is read again.
        return [pluginFramesKey(name), pluginsQuery(project).queryKey];
      default:
        return [];
    }
  }
  switch (topic) {
    case "snapshot":
      // Artifact publishes and schedule runs move the snapshot as well as their own lists.
      return [
        snapshotQuery(project).queryKey,
        artifactsKey(project),
        schedulesQuery(project).queryKey,
      ];
    case "sessions":
      return [sessionsQuery(project).queryKey];
    case "artifacts":
      return [artifactsKey(project)];
    case "chantiers":
      return [chantiersQuery(project).queryKey];
    case "lenses":
      return [lensesKey(project)];
    case "message-pins":
      return [messagePinsKey(project)];
    case "todos":
      return [todosKey(project)];
    case "processes":
      return [processesQuery(project).queryKey];
    case "usage":
      return [usageStatusQuery(project).queryKey];
    case "agent-counts":
      return [agentCountsQuery(project).queryKey];
    case "upgrade":
      return [upgradeQuery.queryKey];
    case "preflight":
      return [preflightQuery.queryKey];
    case "mcp-auth":
      return [mcpServersQuery().queryKey];
    case "skills":
      return [skillsQuery().queryKey];
    case "mimic":
      // Mimic coming up or going is also what the setup's preflight waits on; its own print is local (topics.rs).
      return [mimicQuery(project).queryKey, preflightQuery.queryKey];
    case "node-approvals":
      return [nodeApprovalsQuery.queryKey];
    case "approvals":
      return [userApprovalsQuery.queryKey];
    default:
      return [];
  }
}

/** Invalidate each key once per batch, so overlapping topics do not restart an active read. */
export async function invalidateTopics(
  queryClient: QueryClient,
  project: string,
  topics: readonly string[],
): Promise<void> {
  const seen = new Set<string>();
  const pending: Promise<void>[] = [];
  for (const topic of topics) {
    for (const queryKey of topicKeys(project, topic)) {
      const hash = hashKey(queryKey);
      if (!seen.has(hash)) {
        seen.add(hash);
        pending.push(queryClient.invalidateQueries({ queryKey }));
      }
    }
  }
  await Promise.all(pending);
}
