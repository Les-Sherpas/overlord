/**
 * A task's pull requests as the Tasks table and the ticket panel draw them (`Subject.links`, read by overlordd from
 * every repository the task opened a pull request in): one chip per link in the PR column, one entry per link in the
 * panel, each with its merge slot, its review and its head's CI.
 */

import type { FailedCheck, LinkChecks, TaskLink } from "@overlord/api/client/types.gen";
import { linksText } from "./links.i18n";

/** What a link's head's checks say, worst first: one failed, one still running, all passed, none read. */
export type LinkCi = "fail" | "pending" | "pass" | "none";

/** What the PR column says for a task with no link. */
export function noLinksText(): string {
  return linksText("noLinks");
}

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
const STATE_WORDS = {
  closed: "stateClosed",
  merged: "stateMerged",
  open: "stateOpen",
  pending: "statePending",
  refused: "stateRefused",
} as const;

export function linkStateWords(state: string): string {
  return Object.hasOwn(STATE_WORDS, state)
    ? linksText(STATE_WORDS[state as keyof typeof STATE_WORDS])
    : state;
}

/** What a slot's state means to the reader; a state this build does not know reads "live". */
const SLOT_WORDS = {
  called: "slotCalled",
  cancelled: "slotCancelled",
  expired: "slotExpired",
  merged: "slotMerged",
  ordered: "slotOrdered",
  preparing: "slotPreparing",
  ready: "slotReady",
} as const;

export function slotWords(state: string | null): string {
  const key = state ?? "";
  return linksText(
    Object.hasOwn(SLOT_WORDS, key) ? SLOT_WORDS[key as keyof typeof SLOT_WORDS] : "slotLive",
  );
}

/** The CI verdict in words, counts included: `CI 12 passed, 1 pending, 2 failed`; null with nothing read. */
export function ciWords(checks: LinkChecks): string | null {
  const parts = [
    checks.pass > 0 ? linksText("passed", { n: checks.pass }) : null,
    checks.pending > 0 ? linksText("pending", { n: checks.pending }) : null,
    checks.fail.length > 0 ? linksText("failed", { n: checks.fail.length }) : null,
  ].filter((part) => part !== null);
  return parts.length === 0 ? null : linksText("ci", { parts: parts.join(", ") });
}

/** What a link is called: `#1077`, else its branch while it has no pull request, else `pending`. */
function linkLabel(link: TaskLink): string {
  if (link.pr !== null) {
    return `#${link.pr}`;
  }
  return link.branch === "" ? linksText("pendingLabel") : link.branch;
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
  readonly ci: LinkCi;
  /** The merge slot carrying it (`#86`), copied on click; null with none. */
  readonly slot: string | null;
  /** The link in words, its state, slot, review and CI: the chip's tooltip and accessible name. */
  readonly words: string;
};

export function linkChip(link: TaskLink): LinkChip {
  const repo = repoName(link.repo);
  const label = linkLabel(link);
  const slot = link.slot === null ? null : `#${link.slot}`;
  const words = [
    `${repo} ${label} ${linkStateWords(link.state)}`,
    slot === null ? null : linksText("mergeSlotChip", { slot, words: slotWords(link.slot_state) }),
    link.review === null || link.review === ""
      ? null
      : linksText("reviewChip", { review: link.review }),
    ciWords(link.checks),
  ].filter((part) => part !== null);
  return {
    ci: ciOf(link.checks),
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
  /** `les-sherpas/overlord into main`: the whole repository and the base. */
  readonly target: string;
  /** `Merge slot #86 called to merge`; null with no slot. */
  readonly slot: string | null;
  /** `Review approved (abc1234)`; null with none. */
  readonly review: string | null;
  /** `CI 12 passed · 1 pending · 2 failed · 2 ignored`, or that no check was read yet. */
  readonly ci: string;
  readonly failed: readonly FailedCheckView[];
};

function ciLine(checks: LinkChecks): string {
  const parts = [
    checks.pass > 0 ? linksText("passed", { n: checks.pass }) : null,
    checks.pending > 0 ? linksText("pending", { n: checks.pending }) : null,
    checks.fail.length > 0 ? linksText("failed", { n: checks.fail.length }) : null,
    checks.ignored > 0 ? linksText("ignored", { n: checks.ignored }) : null,
  ].filter((part) => part !== null);
  return parts.length === 0 ? linksText("noChecks") : linksText("ci", { parts: parts.join(" · ") });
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

export function linkDetail(link: TaskLink): LinkDetail {
  return {
    ci: ciLine(link.checks),
    failed: link.checks.fail.map(failedView),
    key: link.link,
    review:
      link.review === null || link.review === ""
        ? null
        : linksText("review", { review: link.review }),
    slot:
      link.slot === null
        ? null
        : linksText("mergeSlot", { slot: link.slot, words: slotWords(link.slot_state) }),
    state: linkStateWords(link.state),
    target: link.base === "" ? link.repo : linksText("into", { base: link.base, repo: link.repo }),
    title: `${repoName(link.repo)} ${linkLabel(link)}`,
    url: link.url,
  };
}
