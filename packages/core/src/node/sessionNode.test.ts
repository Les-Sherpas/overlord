import type { SessionNode } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { nodeState, nodeView, sessionNodes } from "./sessionNode";

const NOW = Date.parse("2027-01-15T09:00:00Z");

/** A node that answers, its last `load` 12 seconds ago. */
const ONLINE: SessionNode = {
  load_at: "2027-01-15T08:59:48Z",
  load_average: 0.4219,
  name: "laptop",
  online: true,
  parked: null,
  parked_since: null,
};

describe("a session's node", () => {
  it("is online while it answers and its session is not parked", () => {
    expect(nodeState(ONLINE)).toBe("online");
    expect(nodeView(ONLINE, NOW)).toEqual({
      badge: "laptop",
      lastLoad: "last load 12s ago, load 0.42",
      line: "Runs on node laptop · online · last load 12s ago, load 0.42",
      state: "online",
      stateWord: null,
    });
  });

  it("reads node asleep once its session is parked as silent, with when it was parked", () => {
    const asleep: SessionNode = {
      ...ONLINE,
      load_at: "2027-01-15T08:47:00Z",
      online: false,
      parked: "silent",
      parked_since: "2027-01-15T08:48:00Z",
    };
    const view = nodeView(asleep, NOW);
    expect(view.state).toBe("asleep");
    expect(view.stateWord).toBe("node asleep");
    expect(view.line).toBe(
      "Runs on node laptop · node asleep, parked 12m ago · last load 13m ago, load 0.42",
    );
  });

  it("reads node asleep as soon as it stops answering, before its session is parked", () => {
    const silent: SessionNode = { ...ONLINE, online: false };
    expect(nodeView(silent, NOW).stateWord).toBe("node asleep");
    expect(nodeView(silent, NOW).line).toBe(
      "Runs on node laptop · node asleep · last load 12s ago, load 0.42",
    );
  });

  it("reads node revoked once revoked, even while its uplink still answers", () => {
    const revoked: SessionNode = {
      ...ONLINE,
      parked: "revoked",
      parked_since: "2027-01-15T06:00:00Z",
    };
    expect(nodeView(revoked, NOW).stateWord).toBe("node revoked");
    expect(nodeView(revoked, NOW).line).toBe(
      "Runs on node laptop · node revoked, parked 3h ago · last load 12s ago, load 0.42",
    );
  });

  it("says so when overlordd has heard no load from it yet", () => {
    const fresh: SessionNode = { ...ONLINE, load_at: null, load_average: null, online: false };
    const view = nodeView(fresh, NOW);
    expect(view.lastLoad).toBeNull();
    expect(view.line).toBe("Runs on node laptop · node asleep · no load yet");
  });

  it("drops the load average a load did not carry", () => {
    expect(nodeView({ ...ONLINE, load_average: null }, NOW).lastLoad).toBe("last load 12s ago");
  });
});

describe("the snapshot's node sessions", () => {
  it("are the sessions overlordd reports a node for, by name; a session this machine runs has none", () => {
    const raw = structuredClone(fixture);
    const [first, second] = raw.status.sessions;
    if (first === undefined || second === undefined) {
      throw new Error("the snapshot fixture lists fewer than two sessions");
    }
    Object.assign(first, { node: ONLINE });
    const nodes = sessionNodes(snapshotOf(raw));
    expect([...nodes]).toEqual([[first.name, ONLINE]]);
    expect(nodes.has(second.name)).toBe(false);
  });

  it("are none while the status cannot be read", () => {
    expect(sessionNodes({ ...snapshotOf(fixture), status: null }).size).toBe(0);
  });
});
