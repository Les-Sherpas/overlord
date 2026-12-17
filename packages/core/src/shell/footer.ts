import type { UpgradeStatus } from "@overlord/api/client/types.gen";
import { upgradeQuery } from "@overlord/api/upgrade/query";
import { useQuery } from "@tanstack/react-query";
import { clockTime } from "../time";
import { loud, upgradeWord, versionText } from "../upgrade/upgrade";
import { type Silence, useNotAnswering } from "./notAnswering";
import { shellStateText } from "./shell.i18n";

export type FooterTone = "ok" | "down" | "loud" | "failed" | "busy";

/**
 * What the footer says: its status line and how loud it says it. Not answering outranks any upgrade news; an upgrade
 * state overlordd cannot read says nothing (the menu's Upgrade… still opens the upgrade dialog), so the line stays
 * "Connected".
 */
export function footerStatus(
  silence: Silence | null,
  upgrade: UpgradeStatus | undefined,
): { readonly line: string; readonly tone: FooterTone } {
  if (silence !== null) {
    return {
      line: shellStateText("notAnsweringSince", { time: clockTime(silence.since) }),
      tone: "down",
    };
  }
  if (upgrade === undefined || upgrade.state === "unknown") {
    return { line: shellStateText("connected"), tone: "ok" };
  }
  if (upgrade.state === "failed") {
    return { line: upgradeWord(upgrade), tone: "failed" };
  }
  if (loud(upgrade)) {
    return { line: upgradeWord(upgrade), tone: "loud" };
  }
  if (upgrade.state === "running") {
    return { line: upgradeWord(upgrade), tone: "busy" };
  }
  return { line: upgradeWord(upgrade), tone: "ok" };
}

/** What overlordd's footer cell draws: whether it answers, its installed version, the upgrade and the line they make. */
export type FooterModel = {
  readonly silent: boolean;
  readonly upgrade: UpgradeStatus | undefined;
  readonly status: { readonly line: string; readonly tone: FooterTone };
  /** The installed version, null while none is read. */
  readonly version: string | null;
  /** The cell's name for assistive tech: `overlord 0.3.0`. */
  readonly name: string;
  /** Whether an upgrade is waiting and overlordd answers: the cell says so in its icon. */
  readonly filled: boolean;
};

export function useFooter(): FooterModel {
  const silence = useNotAnswering();
  const upgrade = useQuery(upgradeQuery).data;
  const installed = upgrade?.installed ?? null;
  const version = installed === null ? null : versionText(installed);
  return {
    filled: upgrade !== undefined && loud(upgrade) && silence === null,
    name: version === null ? "overlord" : `overlord ${version}`,
    silent: silence !== null,
    status: footerStatus(silence, upgrade),
    upgrade,
    version,
  };
}
