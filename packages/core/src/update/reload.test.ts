import { describe, expect, it } from "vitest";
import { pageBusy, reloadDecision, upgradeRequestedSince } from "./reload";

const FACTS = {
  busy: false,
  requested: false,
  pageBuild: "a1",
  reloadedFor: null,
  servedBuild: "b2",
};

describe("reloadDecision", () => {
  it("stays on the build the page runs, however the worker is asked", () => {
    expect(reloadDecision({ ...FACTS, servedBuild: "a1", requested: true })).toBe("stay");
  });

  it("reloads an idle page at once onto a new build", () => {
    expect(reloadDecision(FACTS)).toBe("reload");
  });

  it("defers an automatic upgrade while the page holds something a reload would lose", () => {
    expect(reloadDecision({ ...FACTS, busy: true })).toBe("defer");
  });

  it("reloads a manual upgrade at once, even on a busy page: its drafts are carried over", () => {
    expect(reloadDecision({ ...FACTS, busy: true, requested: true })).toBe("reload");
  });

  it("does not reload again for a build this tab already reloaded onto, so a stale page cannot loop", () => {
    expect(reloadDecision({ ...FACTS, reloadedFor: "b2", requested: true })).toBe("stay");
  });

  it("reloads again for a later build than the one the tab last reloaded onto", () => {
    expect(reloadDecision({ ...FACTS, reloadedFor: "b2", servedBuild: "c3" })).toBe("reload");
  });
});

describe("upgradeRequestedSince", () => {
  it("is true for a request made after the page loaded, false for one before or none", () => {
    expect(upgradeRequestedSince(1_000, 999_000)).toBe(true);
    expect(upgradeRequestedSince(998, 999_000)).toBe(false);
    expect(upgradeRequestedSince(null, 0)).toBe(false);
  });
});

describe("pageBusy", () => {
  const idle = { dialogOpen: false, hidden: false, typing: false, unkeptDraft: false };

  it("counts an open dialog or an unkept draft anywhere, and typing only on a page in view", () => {
    expect(pageBusy(idle)).toBe(false);
    expect(pageBusy({ ...idle, dialogOpen: true, hidden: true })).toBe(true);
    expect(pageBusy({ ...idle, unkeptDraft: true, hidden: true })).toBe(true);
    expect(pageBusy({ ...idle, typing: true })).toBe(true);
    expect(pageBusy({ ...idle, typing: true, hidden: true })).toBe(false);
  });
});
