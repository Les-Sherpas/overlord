import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { agentCountsQuery } from "../agentCounts/query";
import { userApprovalsQuery } from "../approvals/approvals";
import { artifactsKey, artifactsQuery, frameKey } from "../artifacts/api";
import { chantiersQuery } from "../chantiers/query";
import { messagePinsKey } from "../chat/messagePins";
import { sessionLastRequestQuery, sessionStatusQuery } from "../chat/query";
import { titlesKey } from "../chat/titles";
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
import { changedTopics, invalidateTopics, topicKeys } from "./changes";
import { sessionsQuery } from "./query";

const P = "/p";

describe("a change's topics", () => {
  it("reads the topics of a changed event, and nothing from data that does not fit", () => {
    expect(changedTopics('{"topics":["snapshot","status:w1:p1"]}')).toEqual([
      "snapshot",
      "status:w1:p1",
    ]);
    expect(changedTopics("not json")).toEqual([]);
    expect(changedTopics('{"topic":"snapshot"}')).toEqual([]);
  });

  it("maps a topic to its read's query, a session's after the first colon, and an unknown topic to none", () => {
    expect(topicKeys(P, "snapshot")).toEqual([
      snapshotQuery(P).queryKey,
      artifactsKey(P),
      schedulesQuery(P).queryKey,
    ]);
    expect(topicKeys(P, "sessions")).toEqual([sessionsQuery(P).queryKey]);
    expect(topicKeys(P, "processes")).toEqual([processesQuery(P).queryKey]);
    expect(topicKeys(P, "usage")).toEqual([usageStatusQuery(P).queryKey]);
    expect(topicKeys(P, "agent-counts")).toEqual([agentCountsQuery(P).queryKey]);
    expect(topicKeys(P, "upgrade")).toEqual([upgradeQuery.queryKey]);
    expect(topicKeys(P, "preflight")).toEqual([preflightQuery.queryKey]);
    expect(topicKeys(P, "mcp-auth")).toEqual([mcpServersQuery().queryKey]);
    expect(topicKeys(P, "skills")).toEqual([skillsQuery().queryKey]);
    expect(topicKeys(P, "node-approvals")).toEqual([nodeApprovalsQuery.queryKey]);
    expect(topicKeys(P, "approvals")).toEqual([userApprovalsQuery.queryKey]);
    expect(topicKeys(P, "message-pins")).toEqual([messagePinsKey(P)]);
    expect(topicKeys(P, "chantiers")).toEqual([chantiersQuery(P).queryKey]);
    expect(topicKeys(P, "lenses")).toEqual([lensesKey(P)]);
    expect(topicKeys(P, "todos")).toEqual([todosKey(P)]);
    expect(topicKeys(P, "status:w1:p1")).toEqual([
      sessionStatusQuery("w1:p1", P).queryKey,
      sessionLastRequestQuery("w1:p1", P).queryKey,
    ]);
    expect(topicKeys(P, "titles:Ann")).toEqual([titlesKey("Ann", P)]);
    expect(topicKeys(P, "artifact:art-k3j9x2qd")).toEqual([frameKey(P, "art-k3j9x2qd")]);
    expect(topicKeys(P, "artifacts")).toEqual([artifactsKey(P)]);
    expect(topicKeys(P, "plugin:probe@overlord")).toEqual([pluginSettingsKey(P, "probe@overlord")]);
    expect(topicKeys(P, "plugin-files:probe@overlord")).toEqual([]);
    expect(topicKeys(P, "coming-soon")).toEqual([]);
    expect(topicKeys(P, "coming:soon")).toEqual([]);
  });

  it("loads a dev plugin's frames and manifest again when its folder changes, its id after the first colon", () => {
    expect(topicKeys(P, "plugin-dev:my-plugin@dev")).toEqual([
      pluginFramesKey("my-plugin@dev"),
      pluginsQuery(P).queryKey,
    ]);
  });

  it("reads the preflight again when Mimic's state moves: the preflight's own print is local", () => {
    expect(topicKeys(P, "mimic")).toEqual([mimicQuery(P).queryKey, preflightQuery.queryKey]);
  });

  it("refreshes a filtered artifact list once per batch, without aborting its refresh", async () => {
    const client = new QueryClient();
    const { queryKey } = artifactsQuery(P, { session: "Ann" });
    const aborted = vi.fn();
    const queryFn = vi.fn(async ({ signal }: { signal: AbortSignal }) => {
      signal.addEventListener("abort", aborted, { once: true });
      return "updated";
    });
    const observer = new QueryObserver(client, {
      initialData: "old",
      queryFn,
      queryKey,
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => undefined);
    try {
      await invalidateTopics(client, P, ["snapshot", "artifacts"]);
      expect(queryFn).toHaveBeenCalledTimes(1);
      expect(aborted).not.toHaveBeenCalled();
      expect(observer.getCurrentResult().data).toBe("updated");
      await invalidateTopics(client, P, ["artifacts"]);
      expect(queryFn).toHaveBeenCalledTimes(2);
    } finally {
      unsubscribe();
    }
  });

  it("refreshes the active schedule list once and only marks a closed list stale", async () => {
    const client = new QueryClient();
    const { queryKey } = schedulesQuery(P);
    const queryFn = vi.fn(async () => "updated");
    const observer = new QueryObserver(client, {
      initialData: "old",
      queryFn,
      queryKey,
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => undefined);
    try {
      await invalidateTopics(client, P, ["snapshot", "snapshot"]);
      expect(queryFn).toHaveBeenCalledTimes(1);
      expect(observer.getCurrentResult().data).toBe("updated");
    } finally {
      unsubscribe();
    }
    await invalidateTopics(client, P, ["snapshot"]);
    expect(client.getQueryState(queryKey)?.isInvalidated).toBe(true);
    expect(queryFn).toHaveBeenCalledTimes(1);
  });
});
