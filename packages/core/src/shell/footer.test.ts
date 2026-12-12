import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { clockTime } from "../time";
import { footerStatus } from "./footer";

const A = "0.3.0";
const B = "0.4.0";

const AVAILABLE: UpgradeStatus = {
  auto: false,
  check_error: null,
  checked_ts: 1_800_000_000,
  fire_ts: null,
  host_managed: null,
  installs_now: true,
  log_tail: null,
  installed: A,
  installed_commit: "a".repeat(40),
  installed_why: null,
  requested_by_hand_ts: null,
  latest: B,
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0",
  outcome: null,
  workspace: "/perso/workspace",
  requested_ts: null,
  state: "available",
  target: B,
};
const CURRENT: UpgradeStatus = { ...AVAILABLE, state: "current", target: null };

describe("footerStatus", () => {
  it("says not answering over any upgrade news, then the upgrade's state, then connected", () => {
    const silence = { since: new Date(2026, 0, 1, 6, 31).getTime() };
    expect(footerStatus(silence, AVAILABLE)).toEqual({
      line: `Not answering since ${clockTime(silence.since)}`,
      tone: "down",
    });
    expect(footerStatus(null, AVAILABLE)).toEqual({
      line: "Update available · 0.4.0",
      tone: "loud",
    });
    expect(footerStatus(null, { ...AVAILABLE, state: "failed" })).toEqual({
      line: "Upgrade failed",
      tone: "failed",
    });
    expect(footerStatus(null, { ...AVAILABLE, requested_ts: 1, state: "running" })).toEqual({
      line: "Upgrading…",
      tone: "busy",
    });
    expect(footerStatus(null, CURRENT)).toEqual({ line: "Up to date", tone: "ok" });
    expect(footerStatus(null, undefined)).toEqual({ line: "Connected", tone: "ok" });
    // A version overlordd cannot read is no news: "Version unknown" never shows, Upgrade… stays in the menu.
    expect(footerStatus(null, { ...CURRENT, installed: null, state: "unknown" })).toEqual({
      line: "Connected",
      tone: "ok",
    });
  });
});
