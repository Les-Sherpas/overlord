// @vitest-environment jsdom

import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { readAlerts } from "./alerts";

const panelOf = (patch: Record<string, unknown>) => snapshotOf({ ...fixture, ...patch });

const host = {
  id: "host:memory-pressure:1796644800.000",
  key: "memory-pressure",
  what: "builds paused",
  why: "memory at 82%: the oldest build keeps running",
  since: "2026-12-07T12:00:00Z",
  expires: "2026-12-07T12:02:00Z",
};

describe("readAlerts host alerts", () => {
  it("draws a host alert with its own words and no remedy", () => {
    const panel = panelOf({ host_alerts: [host] });
    const [alert] = readAlerts(panel, panel.vocab);
    expect(alert).toMatchObject({
      keys: [host.id],
      sessions: [],
      what: "builds paused",
      why: "memory at 82%: the oldest build keeps running",
      short: "builds paused",
      detail: null,
      remedy: null,
    });
  });

  it("leaves a dismissed episode out and shows the next episode of the same key", () => {
    const dismissed = panelOf({ host_alerts: [host], dismissed: [host.id] });
    expect(readAlerts(dismissed, dismissed.vocab)).toEqual([]);
    const next = { ...host, id: "host:memory-pressure:1796648400.000" };
    const again = panelOf({ host_alerts: [next], dismissed: [host.id] });
    expect(readAlerts(again, again.vocab)).toHaveLength(1);
  });
});

describe("readAlerts names each session's task", () => {
  it("gives a session its current open task's title, and none to one that holds no open task", () => {
    const panel = panelOf({
      status: {
        ...fixture.status,
        incidents: [
          { error: "429", model: "m", profile: "worker", retries: 1, session: "Bob", since: null },
          { error: "429", model: "m", profile: "worker", retries: 1, session: "Cy", since: null },
        ],
      },
    });
    const [bob, cy] = readAlerts(panel, panel.vocab);
    expect(bob?.tasks).toEqual({ Bob: "Bust the asset cache" });
    expect(cy?.tasks).toEqual({});
  });
});

describe("readAlerts names a session the host runs with no record", () => {
  const ghost = {
    name: "Ghost",
    reason: "absent",
    agent: "overlord",
    bound: true,
    status: "idle",
    pane_gone: false,
  };

  it("draws it first, with no remedy, and says why it can do nothing", () => {
    const panel = panelOf({
      status: {
        ...fixture.status,
        sessions: fixture.status.sessions.map((a) =>
          a.name === "Ann" ? { ...a, pane_gone: true } : a,
        ),
        unrecorded: [ghost],
      },
    });
    const alerts = readAlerts(panel, panel.vocab);
    expect(alerts[0]).toMatchObject({
      keys: ["unrecorded:Ghost"],
      sessions: [],
      tasks: {},
      short: "Ghost has no record",
      what: "Ghost runs with no session record",
      why: "its sessions row was deleted, so it can do nothing: every call it makes is refused",
      detail: null,
      remedy: null,
    });
    expect(alerts.map((a) => a.short)).toEqual(["Ghost has no record", "Ann stopped"]);
  });

  it("says a retired record was retired", () => {
    const panel = panelOf({
      status: { ...fixture.status, unrecorded: [{ ...ghost, reason: "retired" }] },
    });
    expect(readAlerts(panel, panel.vocab)[0]?.why).toContain("its sessions row is retired");
  });

  it("leaves a dismissed one out", () => {
    const panel = panelOf({
      status: { ...fixture.status, unrecorded: [ghost] },
      dismissed: ["unrecorded:Ghost"],
    });
    expect(readAlerts(panel, panel.vocab)).toEqual([]);
  });
});

describe("readAlerts orders by severity", () => {
  it("puts the stopped sessions first, then the stuck ones in their own order, then the host's", () => {
    const panel = panelOf({
      host_alerts: [host],
      status: {
        ...fixture.status,
        incidents: [
          { error: "429", model: "m", profile: "worker", retries: 1, session: "Cy", since: null },
          { error: "429", model: "m", profile: "worker", retries: 1, session: "Bob", since: null },
        ],
        sessions: fixture.status.sessions.map((a) =>
          a.name === "Ann" ? { ...a, pane_gone: true } : { ...a, pane_gone: false },
        ),
      },
    });
    expect(readAlerts(panel, panel.vocab).map((a) => a.short)).toEqual([
      "Ann stopped",
      "Cy stuck",
      "Bob stuck",
      "builds paused",
    ]);
  });
});
