import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { clockTime, msOf } from "../time";

/** A release version as the app names it: `0.4.0`, or `none` for an install with no version. */
export function versionText(version: string | null): string {
  return version ?? "none";
}

/** The upgrade's state in a few words: the rail footer's status line. */
export function upgradeWord(s: UpgradeStatus): string {
  switch (s.state) {
    case "available":
      return `Update available · ${versionText(s.target)}`;
    case "failed":
      return "Upgrade failed";
    case "armed":
      return s.fire_ts === null ? "Upgrading soon" : `Upgrading at ${clockTime(msOf(s.fire_ts))}`;
    case "running":
      return "Upgrading…";
    case "current":
      return "Up to date";
    case "unknown":
      return "Version unknown";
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
      return `Release ${target} is out; ${versionText(s.installed)} is installed.`;
    case "failed":
      return `The upgrade to ${target} failed (${(s.outcome ?? "").replace(/^failed: /u, "")}). Upgrade now tries it again.`;
    case "armed":
      return `Upgrading to ${target} at ${s.fire_ts === null ? "the next check" : clockTime(msOf(s.fire_ts))}.`;
    case "running":
      return `Upgrading to ${target} since ${s.requested_ts === null ? "now" : clockTime(msOf(s.requested_ts))}: the app restarts when it is done.`;
    case "current":
      // Past the newest release: a dev build, or an update channel that is behind; it is never downgraded.
      return s.latest !== null && s.latest !== s.installed
        ? `${versionText(s.installed)} is installed, past the newest release, ${s.latest}.`
        : `${versionText(s.installed)} is the latest release.`;
    case "unknown":
      return s.installed === null
        ? `This install names no release version${s.installed_why === null ? "" : ` (${s.installed_why})`}.`
        : `${s.installed} is installed; no release check has answered yet.`;
    default:
      return s.state satisfies never;
  }
}

/** When GitHub was last asked, and why that check failed. */
export function checkedLine(s: UpgradeStatus): string {
  if (s.checked_ts === null) {
    return "GitHub has not been asked yet.";
  }
  const at = `Releases checked at ${clockTime(msOf(s.checked_ts))}`;
  return s.check_error === null ? `${at}.` : `${at}, which failed: ${s.check_error}.`;
}

/**
 * Whether Upgrade now is offered: something to install, a failure to retry, or a countdown to fire now; only where an
 * upgrade job installs releases (the Mac's, an apt server's upgrade unit), never where the host's image or install does.
 */
export function canUpgrade(s: UpgradeStatus): boolean {
  return s.installs_now && (s.state === "available" || s.state === "failed" || s.state === "armed");
}
