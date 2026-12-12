import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { clockTime } from "../time";
import { canUpgrade, summary, upgradeWord } from "./upgrade";

const AVAILABLE: UpgradeStatus = {
  auto: false,
  check_error: null,
  checked_ts: 1_800_000_000,
  fire_ts: null,
  host_managed: null,
  installs_now: true,
  log_tail: null,
  installed: "0.3.0",
  installed_commit: "a".repeat(40),
  installed_why: null,
  requested_by_hand_ts: null,
  latest: "0.4.0",
  notes_url: "https://github.com/Les-Sherpas/overlord/releases/tag/v0.4.0",
  outcome: null,
  workspace: "/perso/workspace",
  requested_ts: null,
  state: "available",
  target: "0.4.0",
};

describe("upgradeWord", () => {
  it("names each state", () => {
    expect(upgradeWord(AVAILABLE)).toBe("Update available · 0.4.0");
    expect(upgradeWord({ ...AVAILABLE, state: "current", target: null })).toBe("Up to date");
    expect(upgradeWord({ ...AVAILABLE, state: "failed" })).toBe("Upgrade failed");
    expect(upgradeWord({ ...AVAILABLE, requested_ts: 1, state: "running" })).toBe("Upgrading…");
    expect(upgradeWord({ ...AVAILABLE, fire_ts: 1_800_000_600, state: "armed" })).toBe(
      `Upgrading at ${clockTime(1_800_000_600_000)}`,
    );
    expect(upgradeWord({ ...AVAILABLE, installed: null, state: "unknown", target: null })).toBe(
      "Version unknown",
    );
  });
});

describe("summary", () => {
  it("names an install past the newest release instead of calling it the latest", () => {
    const current = { ...AVAILABLE, installed: "0.4.0", state: "current", target: null } as const;
    expect(summary(current)).toBe("0.4.0 is the latest release.");
    expect(summary({ ...current, latest: "0.3.0" })).toBe(
      "0.4.0 is installed, past the newest release, 0.3.0.",
    );
  });
});

describe("canUpgrade", () => {
  it("offers Upgrade now for what can be installed, and only where an upgrade job installs releases", () => {
    expect(canUpgrade(AVAILABLE)).toBe(true);
    expect(canUpgrade({ ...AVAILABLE, state: "failed" })).toBe(true);
    expect(canUpgrade({ ...AVAILABLE, fire_ts: 1_800_000_600, state: "armed" })).toBe(true);
    expect(canUpgrade({ ...AVAILABLE, state: "current", target: null })).toBe(false);
    expect(canUpgrade({ ...AVAILABLE, requested_ts: 1, state: "running" })).toBe(false);
    // An apt server: apt upgrades it nightly, and Upgrade now asks its upgrade unit at once.
    expect(canUpgrade({ ...AVAILABLE, host_managed: "apt also installs…" })).toBe(true);
    expect(
      canUpgrade({
        ...AVAILABLE,
        host_managed: "Upgrades come from the host.",
        installs_now: false,
      }),
    ).toBe(false);
  });
});
