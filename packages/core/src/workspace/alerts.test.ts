// @vitest-environment jsdom

import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { describe, expect, it } from "vitest";
import { readAlerts } from "./alerts";

const panelOf = (patch: Record<string, unknown>) => snapshotOf({ ...fixture, ...patch });

/** Before the host alert's `expires`. */
const NOW = Date.parse("2026-12-07T12:01:00Z");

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
    const [alert] = readAlerts(panel, NOW);
    expect(alert).toMatchObject({
      keys: [host.id],
      sessions: [],
      what: "builds paused",
      why: "memory at 82%: the oldest build keeps running",
      short: "builds paused",
      detail: null,
      remedy: null,
      since: host.since,
    });
    expect(alert?.clears).toMatch(/^the process that raised it clears it, or at /u);
  });

  it("is gone once its expiry passed, though the snapshot still lists it", () => {
    const panel = panelOf({ host_alerts: [host] });
    expect(readAlerts(panel, Date.parse(host.expires))).toEqual([]);
  });

  it("clears only by its raiser when it has no expiry", () => {
    const panel = panelOf({ host_alerts: [{ ...host, expires: null }] });
    expect(readAlerts(panel, NOW)[0]?.clears).toBe("the process that raised it clears it");
  });

  it("leaves a dismissed episode out and shows the next episode of the same key", () => {
    const dismissed = panelOf({ host_alerts: [host], dismissed: [host.id] });
    expect(readAlerts(dismissed, NOW)).toEqual([]);
    const next = { ...host, id: "host:memory-pressure:1796648400.000" };
    const again = panelOf({ host_alerts: [next], dismissed: [host.id] });
    expect(readAlerts(again, NOW)).toHaveLength(1);
  });
});

describe("readAlerts draws no provider incident", () => {
  it("leaves a live incident to its ticket's provider-incident card", () => {
    const panel = panelOf({
      status: {
        ...fixture.status,
        incidents: [
          { error: "429", model: "m", profile: "worker", retries: 3, session: "Bob", since: null },
        ],
        sessions: fixture.status.sessions.map((a) => ({ ...a, pane_gone: false })),
      },
    });
    expect(readAlerts(panel, NOW)).toEqual([]);
  });
});

describe("readAlerts names each session's task", () => {
  it("gives a stopped session its current open task's title, and none to one that holds no open task", () => {
    const panel = panelOf({
      status: {
        ...fixture.status,
        sessions: fixture.status.sessions.map((a) => ({ ...a, pane_gone: true })),
      },
    });
    const [stopped] = readAlerts(panel, NOW);
    expect(stopped?.tasks).toMatchObject({ Bob: "Bust the asset cache" });
    expect(Object.keys(stopped?.tasks ?? {})).not.toContain("Cy");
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
    const alerts = readAlerts(panel, NOW);
    expect(alerts[0]).toMatchObject({
      keys: ["unrecorded:Ghost"],
      sessions: [],
      tasks: {},
      short: "Ghost has no record",
      what: "Ghost runs with no session record",
      why: "its sessions row was deleted, so it can do nothing: every call it makes is refused",
      detail: null,
      remedy: null,
      clears: "overlordd stops Ghost's child",
      since: null,
    });
    expect(alerts.map((a) => a.short)).toEqual(["Ghost has no record", "Ann stopped"]);
    expect(alerts[1]?.clears).toBe("Ann runs again");
  });

  it("says a retired record was retired", () => {
    const panel = panelOf({
      status: { ...fixture.status, unrecorded: [{ ...ghost, reason: "retired" }] },
    });
    expect(readAlerts(panel, NOW)[0]?.why).toContain("its sessions row is retired");
  });

  it("leaves a dismissed one out", () => {
    const panel = panelOf({
      status: { ...fixture.status, unrecorded: [ghost] },
      dismissed: ["unrecorded:Ghost"],
    });
    expect(readAlerts(panel, NOW)).toEqual([]);
  });
});

describe("readAlerts orders by severity", () => {
  it("puts the sessions with no record first, then the stopped ones, then the host's", () => {
    const panel = panelOf({
      host_alerts: [host],
      status: {
        ...fixture.status,
        sessions: fixture.status.sessions.map((a) =>
          a.name === "Ann" ? { ...a, pane_gone: true } : { ...a, pane_gone: false },
        ),
        unrecorded: [
          {
            name: "Ghost",
            reason: "absent",
            agent: "overlord",
            bound: true,
            status: "idle",
            pane_gone: false,
          },
        ],
      },
    });
    expect(readAlerts(panel, NOW).map((a) => a.short)).toEqual([
      "Ghost has no record",
      "Ann stopped",
      "builds paused",
    ]);
  });
});
