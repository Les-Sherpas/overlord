import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { clockTime, msOf } from "../time";
import { upgradeText } from "./upgrade.i18n";

/** A release version as the app names it: `0.4.0`, or `none` for an install with no version. */
export function versionText(version: string | null): string {
  return version ?? upgradeText("none");
}

/** The upgrade's state in a few words: the rail footer's status line. */
export function upgradeWord(s: UpgradeStatus): string {
  switch (s.state) {
    case "available":
      return upgradeText("available", { version: versionText(s.target) });
    case "failed":
      return upgradeText("failed");
    case "running":
      return upgradeText("running");
    case "current":
      return upgradeText("current");
    case "unknown":
      return upgradeText("unknown");
    default:
      return s.state satisfies never;
  }
}

/** An upgrade waiting or failed: the footer takes the primary's fill, in the icon rail too. */
export function loud(s: UpgradeStatus): boolean {
  return s.state === "available" || s.state === "failed";
}

/** One sentence for the state. */
export function summary(s: UpgradeStatus): string {
  const target = versionText(s.target);
  switch (s.state) {
    case "available":
      return upgradeText("summaryAvailable", { installed: versionText(s.installed), target });
    case "failed":
      return upgradeText("summaryFailed", {
        outcome: (s.outcome ?? "").replace(/^failed: /u, ""),
        target,
      });
    case "running":
      return upgradeText("summaryRunning", {
        since: s.requested_ts === null ? upgradeText("now") : clockTime(msOf(s.requested_ts)),
        target,
      });
    case "current":
      // Past the newest release: a dev build, or an update channel that is behind; it is never downgraded.
      return s.latest !== null && s.latest !== s.installed
        ? upgradeText("summaryPast", { installed: versionText(s.installed), latest: s.latest })
        : upgradeText("summaryLatest", { installed: versionText(s.installed) });
    case "unknown":
      if (s.installed !== null) {
        return upgradeText("summaryUnchecked", { installed: s.installed });
      }
      return s.installed_why === null
        ? upgradeText("summaryNoVersion")
        : upgradeText("summaryNoVersionWhy", { why: s.installed_why });
    default:
      return s.state satisfies never;
  }
}

/** When GitHub was last asked, and why that check failed. */
export function checkedLine(s: UpgradeStatus): string {
  if (s.checked_ts === null) {
    return upgradeText("neverChecked");
  }
  const time = clockTime(msOf(s.checked_ts));
  return s.check_error === null
    ? upgradeText("checkedAt", { time })
    : upgradeText("checkedFailed", { error: s.check_error, time });
}

/**
 * Whether Upgrade now is offered: something to install or a failure to retry; only where an upgrade job installs
 * releases (an apt server's upgrade unit), never where the host's image or install does.
 */
export function canUpgrade(s: UpgradeStatus): boolean {
  return s.installs_now && (s.state === "available" || s.state === "failed");
}
