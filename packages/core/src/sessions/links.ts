/**
 * A task's pull requests as the Tasks table and the ticket panel draw them (`Subject.links`, read by overlordd from
 * every repository the task opened a pull request in): one chip per link in the PR column, one entry per link in the
 * panel, each with its merge slot, its self-review and its head's CI.
 */

import type { FailedCheck, LinkChecks, TaskLink } from "@overlord/api/client/types.gen";

/** What a link's head's checks say, worst first: one failed, one still running, all passed, none read. */
export type LinkCi = "fail" | "pending" | "pass" | "none";

/** What the PR column says for a task with no link. */
export const NO_LINKS = "No pull request planned";

/** The `name` of `owner/name`; the whole string when it has no owner. */
export function repoName(repo: string): string {
  return repo.slice(repo.lastIndexOf("/") + 1);
}

export function ciOf(checks: LinkChecks): LinkCi {
  if (checks.fail.length > 0) {
    return "fail";
  }
  if (checks.pending > 0) {
    return "pending";
  }
  return checks.pass > 0 ? "pass" : "none";
}

/** What a link's state means to the reader; a state this build does not know reads as itself. */
const STATE_WORDS: Readonly<Record<string, string>> = {
  closed: "closed without merging",
  merged: "merged",
  open: "open",
  pending: "no pull request yet",
  refused: "refused",
};

export function linkStateWords(state: string): string {
  return STATE_WORDS[state] ?? state;
}

/**
 * The states of a link that will never land: `closed` (closed on GitHub without merging, superseded or dropped) and
 * `refused`. Its checks count for nothing: no CI bar, no pending dot, no failed check to fix.
 */
const ENDED_UNMERGED: Readonly<Record<string, true>> = { closed: true, refused: true };

/** Whether `link` ended without merging (`ENDED_UNMERGED`): the task's CI and merge progress ignore it. */
export function linkEndedUnmerged(link: TaskLink): boolean {
  return ENDED_UNMERGED[link.state] === true;
}

/** What a slot's state means to the reader; a state this build does not know reads "live". */
const SLOT_WORDS: Readonly<Record<string, string>> = {
  called: "called to merge",
  cancelled: "cancelled",
  expired: "call expired, waiting to be called again",
  merged: "merged",
  ordered: "ordered, waiting for its grant",
  preparing: "preparing its pull request",
  ready: "granted, ready to merge",
};

export function slotWords(state: string | null): string {
  return SLOT_WORDS[state ?? ""] ?? "live";
}

/** The CI verdict in words, counts included: `CI 12 passed, 1 pending, 2 failed`; null with nothing read. */
export function ciWords(checks: LinkChecks): string | null {
  const parts = [
    checks.pass > 0 ? `${checks.pass} passed` : null,
    checks.pending > 0 ? `${checks.pending} pending` : null,
    checks.fail.length > 0 ? `${checks.fail.length} failed` : null,
  ].filter((part) => part !== null);
  return parts.length === 0 ? null : `CI ${parts.join(", ")}`;
}

/**
 * A slot's self-review in a few words: `self-review: clean` (no finding left open on the head), `self-review: 2 open`,
 * or `no self-review` while its head has none; null for a link with no slot, which no one records a self-review on.
 */
function selfReviewText(link: TaskLink): string | null {
  if (link.slot === null) {
    return null;
  }
  const review = link.self_review;
  if (review === null) {
    return "no self-review";
  }
  return review.findings === 0 ? "self-review: clean" : `self-review: ${review.findings} open`;
}

/** What a link is called: `#1077`, else its branch while it has no pull request, else `pending`. */
function linkLabel(link: TaskLink): string {
  if (link.pr !== null) {
    return `#${link.pr}`;
  }
  return link.branch === "" ? "pending" : link.branch;
}

/** One chip of the PR column. */
export type LinkChip = {
  /** Stable across refreshes: the link's id. */
  readonly key: number;
  /** The repository's short name (`overlord` of `les-sherpas/overlord`). */
  readonly repo: string;
  /** `#1077`, or the branch of a link with no pull request yet. */
  readonly label: string;
  readonly url: string | null;
  /** Its CI dot; `none` for a link that ended without merging, whose checks no longer count. */
  readonly ci: LinkCi;
  /** The merge slot carrying it (`#86`), copied on click; null with none. */
  readonly slot: string | null;
  /** `closed` or `refused`, drawn after the label, for a link that ended without merging; null otherwise. */
  readonly ended: string | null;
  /**
   * The link in words, its state, slot, self-review and CI (left out for a link that ended without merging): the chip's
   * tooltip and accessible name.
   */
  readonly words: string;
};

export function linkChip(link: TaskLink): LinkChip {
  const repo = repoName(link.repo);
  const label = linkLabel(link);
  const slot = link.slot === null ? null : `#${link.slot}`;
  const ended = linkEndedUnmerged(link);
  const words = [
    `${repo} ${label} ${linkStateWords(link.state)}`,
    slot === null ? null : `merge slot ${slot} ${slotWords(link.slot_state)}`,
    selfReviewText(link),
    ended ? null : ciWords(link.checks),
  ].filter((part) => part !== null);
  return {
    ci: ended ? "none" : ciOf(link.checks),
    ended: ended ? link.state : null,
    key: link.link,
    label,
    repo,
    slot,
    url: link.url,
    words: words.join(" · "),
  };
}

/** Where a link's state sorts, least advanced first; a state this build does not know sorts with the open ones. */
const STATE_RANK: Readonly<Record<string, number>> = {
  closed: 2,
  merged: 3,
  open: 1,
  pending: 0,
  refused: 2,
};

/** Wider than any pull request or slot number, so a state's rank decides before its number does. */
const SORT_RANK_STEP = 1e9;

function linkSortValue(link: TaskLink): number {
  return (STATE_RANK[link.state] ?? 1) * SORT_RANK_STEP + (link.pr ?? link.slot ?? 0);
}

/**
 * What the PR column sorts a task by: its least advanced link (pending, then open, then closed or refused, then
 * merged), then that link's pull request number (its slot's while it has none). A task with no link has no value and
 * sorts last.
 */
export function linksSortValue(links: readonly TaskLink[]): number | undefined {
  return links.length === 0 ? undefined : Math.min(...links.map(linkSortValue));
}

/** A failed check as the panel lists it: its page null when it has none. */
export type FailedCheckView = {
  readonly name: string;
  readonly url: string | null;
  readonly step: string | null;
  readonly log: string | null;
};

/** One link as the ticket panel lists it. */
export type LinkDetail = {
  readonly key: number;
  /** `overlord #1077`, or `overlord feat/x` for a link with no pull request yet. */
  readonly title: string;
  readonly url: string | null;
  readonly state: string;
  /** It ended without merging (`linkEndedUnmerged`): the panel draws no CI progress and no failed check for it. */
  readonly endedUnmerged: boolean;
  /** `les-sherpas/overlord into main`: the whole repository and the base. */
  readonly target: string;
  /** `Merge slot #86 called to merge`, the slot line's accessible text; null with no slot. */
  readonly slot: string | null;
  /** The slot's number alone, `#86`, drawn as its tag (never as a pull request's link); null with no slot. */
  readonly slotNumber: string | null;
  /** The slot's state in words, `called to merge`, drawn after its tag; null with no slot. */
  readonly slotState: string | null;
  /** The slot's self-review on its head: `self-review: clean`, `self-review: 2 open`, `no self-review`; null with no slot. */
  readonly selfReview: string | null;
  /** The tool, head and summary of that self-review (`omp-review on abc1234: …`); null with none recorded. */
  readonly selfReviewTitle: string | null;
  /**
   * `CI 12 passed · 1 pending · 2 failed · 2 ignored`, that no check was read yet, or that its CI no longer counts
   * once it ended without merging.
   */
  readonly ci: string;
  readonly failed: readonly FailedCheckView[];
};

function ciLine(checks: LinkChecks): string {
  const parts = [
    checks.pass > 0 ? `${checks.pass} passed` : null,
    checks.pending > 0 ? `${checks.pending} pending` : null,
    checks.fail.length > 0 ? `${checks.fail.length} failed` : null,
    checks.ignored > 0 ? `${checks.ignored} ignored` : null,
  ].filter((part) => part !== null);
  return parts.length === 0 ? "No checks read yet" : `CI ${parts.join(" · ")}`;
}

function failedView(check: FailedCheck): FailedCheckView {
  const log = check.log?.trimEnd() ?? "";
  return {
    log: log === "" ? null : log,
    name: check.name,
    step: check.step === null || check.step === "" ? null : check.step,
    url: check.url === "" ? null : check.url,
  };
}

/** The CI line of a link that ended without merging: its checks, run or not, are not the task's. */
export const ENDED_UNMERGED_CI = "CI not counted: it will not merge";

export function linkDetail(link: TaskLink): LinkDetail {
  const endedUnmerged = linkEndedUnmerged(link);
  return {
    ci: endedUnmerged ? ENDED_UNMERGED_CI : ciLine(link.checks),
    endedUnmerged,
    failed: endedUnmerged ? [] : link.checks.fail.map(failedView),
    key: link.link,
    selfReview: selfReviewText(link),
    selfReviewTitle:
      link.self_review === null
        ? null
        : `${link.self_review.tool} on ${link.self_review.sha.slice(0, 7)}: ${link.self_review.summary}`,
    slot: link.slot === null ? null : `Merge slot #${link.slot} ${slotWords(link.slot_state)}`,
    slotNumber: link.slot === null ? null : `#${link.slot}`,
    slotState: link.slot === null ? null : slotWords(link.slot_state),
    state: linkStateWords(link.state),
    target: link.base === "" ? link.repo : `${link.repo} into ${link.base}`,
    title: `${repoName(link.repo)} ${linkLabel(link)}`,
    url: link.url,
  };
}
