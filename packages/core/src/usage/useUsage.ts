import type { UsageStatus } from "@overlord/api/client/types.gen";
import { USAGE_EVERY_MS, usageStatusQuery } from "@overlord/api/usage/query";
import { useQuery } from "@tanstack/react-query";
import { useNowEvery } from "../now";
import { countdown } from "./mimic-status";
import { usageCoreText } from "./usageCore.i18n";

export type UsageAccount = NonNullable<
  NonNullable<NonNullable<UsageStatus["status"]>["usage"]>["accounts"]
>[number];
type UsageWindow = UsageAccount["sevenDay"];

/** What a window has left, as the status line says it, and its reset while it is ahead. */
export function windowText(name: string, window: UsageWindow, now: number): string | null {
  if (window === null) {
    return null;
  }
  const pct = 100 - Math.min(100, Math.max(0, Math.round(window.usedPct)));
  const left = usageCoreText("windowLeft", { name, pct });
  return window.resetsAt !== null && window.resetsAt > now
    ? usageCoreText("windowResets", { countdown: countdown(window.resetsAt - now), left })
    : left;
}

/**
 * Mimic's status for the usage bar: its answer, none when Mimic does not answer, whether the answer is stale (overlordd
 * is silent: the last one stays), and the clock the countdowns read.
 */
export function useUsage(project: string): {
  readonly answer: UsageStatus | undefined;
  readonly stale: boolean;
  readonly now: number;
} {
  const usage = useQuery(usageStatusQuery(project));
  const now = useNowEvery(USAGE_EVERY_MS);
  return {
    answer: usage.data?.status === null ? undefined : usage.data,
    now,
    stale: usage.isError,
  };
}
