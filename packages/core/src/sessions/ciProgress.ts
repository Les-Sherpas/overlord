/**
 * A link's CI as a progress element (`LinkChecks.runs`, overlordd's last read of the head's gating checks): one segment
 * per check, passed then failed then running then queued, the count done of all, the elapsed time of the longest
 * running check, and the time left when every unfinished check runs with a usual duration from its earlier passed runs
 * (`CheckRun.usual`). With no usual duration for one of them there is no estimate: it is never guessed.
 */

import type { CheckRun, LinkChecks, RunState } from "@overlord/api/client/types.gen";
import { span } from "../chat/fold";
import { msOf, spanShort } from "../time";
import { ciProgressText } from "./ciProgress.i18n";

/** Where the run stands: one check failed, all passed, or still under way. */
export type CiVerdict = "failed" | "passed" | "running";

/** One check as the element's list says it. */
export type CiRunLine = {
  readonly name: string;
  readonly state: RunState;
  /** `passed`, `running`, `queued`… */
  readonly words: string;
  /** How long it ran or has run (`4m 12s`); null while queued or with no start known. */
  readonly duration: string | null;
  /** `usually 9m`, `~2m left`, `past its usual 9m`; null with no usual duration or once finished. */
  readonly usual: string | null;
};

export type CiProgressView = {
  readonly verdict: CiVerdict;
  /** One state per check, in drawing order. */
  readonly segments: readonly RunState[];
  /** `3/5`: finished checks (passed or failed) of all. */
  readonly count: string;
  readonly failed: number;
  /** How long the longest running check has run (`4m 12s`); null when none runs. */
  readonly elapsed: string | null;
  /** `~2m left`, or `past usual time`; null when there is no estimate. */
  readonly left: string | null;
  /** The whole element in words: its accessible name. */
  readonly summary: string;
  /** Every check, in drawing order. */
  readonly lines: readonly CiRunLine[];
};

const ORDER: Readonly<Record<RunState, number>> = { failed: 1, passed: 0, queued: 3, running: 2 };

function stateWords(state: RunState): string {
  return ciProgressText(state);
}

/** Whether a link's checks are under way: read, none failed, and one still running or queued. */
export function ciRunning(checks: LinkChecks): boolean {
  return (
    checks.runs.length > 0 &&
    checks.runs.every((r) => r.state !== "failed") &&
    checks.runs.some((r) => r.state === "running" || r.state === "queued")
  );
}

/** Whether a link's checks are read and one of them failed. */
export function ciFailed(checks: LinkChecks): boolean {
  return checks.runs.some((r) => r.state === "failed");
}

/** Milliseconds a running `run` has run at `now`; null when it is not running. */
function runningMs(run: CheckRun, now: number): number | null {
  return run.state === "running" && run.started !== null
    ? Math.max(0, now - msOf(run.started))
    : null;
}

function durationOf(run: CheckRun, now: number): string | null {
  if (run.state === "running") {
    const ms = runningMs(run, now);
    return ms === null ? null : span(ms);
  }
  return run.started === null || run.finished === null
    ? null
    : span(msOf(run.finished - run.started));
}

function usualOf(run: CheckRun, now: number): string | null {
  if (run.usual === null || run.state === "passed" || run.state === "failed") {
    return null;
  }
  const usual = msOf(run.usual);
  const ran = runningMs(run, now);
  if (ran === null) {
    return ciProgressText("usually", { span: spanShort(usual) });
  }
  return ran >= usual
    ? ciProgressText("pastUsual", { span: spanShort(usual) })
    : ciProgressText("left", { span: spanShort(usual - ran) });
}

/**
 * The time left: the longest of each running check's usual duration less what it has run, when every unfinished check
 * runs with a usual duration; null otherwise. A queued check has not started, so its end cannot be told.
 */
function leftOf(runs: readonly CheckRun[], now: number): string | null {
  const open = runs.filter((r) => r.state === "running" || r.state === "queued");
  let left = 0;
  for (const run of open) {
    const ran = runningMs(run, now);
    if (ran === null || run.usual === null) {
      return null;
    }
    left = Math.max(left, msOf(run.usual) - ran);
  }
  if (open.length === 0) {
    return null;
  }
  return left <= 0
    ? ciProgressText("pastUsualTime")
    : ciProgressText("left", { span: spanShort(left) });
}

/** A link's checks as the progress element draws them at `now` (epoch ms); null when no check was read. */
export function ciProgress(checks: LinkChecks, now: number): CiProgressView | null {
  if (checks.runs.length === 0) {
    return null;
  }
  const runs = checks.runs.toSorted(
    (a, b) => ORDER[a.state] - ORDER[b.state] || a.name.localeCompare(b.name),
  );
  const tally = { failed: 0, passed: 0, queued: 0, running: 0 };
  for (const run of runs) {
    tally[run.state] += 1;
  }
  const verdict: CiVerdict =
    tally.failed > 0 ? "failed" : tally.running + tally.queued > 0 ? "running" : "passed";
  const longest = runs.reduce<number | null>((most, run) => {
    const ms = runningMs(run, now);
    return ms === null ? most : Math.max(most ?? 0, ms);
  }, null);
  const elapsed = longest === null ? null : span(longest);
  const left = verdict === "running" ? leftOf(runs, now) : null;
  const done = tally.passed + tally.failed;
  const count = `${done}/${runs.length}`;
  const states = (["passed", "failed", "running", "queued"] as const)
    .filter((s) => tally[s] > 0)
    .map((s) => ciProgressText("tally", { n: tally[s], state: stateWords(s) }));
  const summary = [
    ciProgressText("done", { count }),
    states.join(", "),
    elapsed === null || verdict !== "running"
      ? null
      : ciProgressText("runningFor", { span: elapsed }),
    left,
  ]
    .filter((part) => part !== null)
    .join(" · ");
  return {
    count,
    elapsed: verdict === "running" ? elapsed : null,
    failed: tally.failed,
    left,
    lines: runs.map((run) => ({
      duration: durationOf(run, now),
      name: run.name,
      state: run.state,
      usual: usualOf(run, now),
      words: stateWords(run.state),
    })),
    segments: runs.map((run) => run.state),
    summary,
    verdict,
  };
}
