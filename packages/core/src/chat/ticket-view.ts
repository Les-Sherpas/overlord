/**
 * What a ticket card draws, read from overlord's facts at every render: the snapshot's tickets and the upgrade's status.
 * The main session's `ticket_card` call names only the tickets; nothing here comes from her words, so a card sent when a
 * pull request was ready shows the ticket closed once it is.
 */
import type { TableTicket, UpgradeStatus } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { clockTime, msOf } from "../time";
import { versionText } from "../upgrade/upgrade";
import { word } from "../vocab";
import { chatText } from "./chat.i18n";
import type { ChipTask } from "./tasks";

/**
 * A ticket's place on its way in: open with a pull request (`pr`), open with no pull request yet (`draft`), or closed
 * (a ticket with a pull request closes itself once it merged).
 */
export type TicketStatus = "pr" | "draft" | "closed";

/** A pull request: its number, and its address when known. */
type Pr = { readonly number: number; readonly url: string | null };

export type TicketView =
  | { readonly kind: "unknown"; readonly slug: string }
  | {
      readonly kind: "ticket";
      readonly task: ChipTask;
      readonly status: TicketStatus;
      /** The pull request overlord recorded for it; null for none. */
      readonly pr: Pr | null;
    };

/** The ticket's pull request: its newest link that names one; null for none. */
function ownPr(s: TableTicket): Pr | null {
  let newest: Pr | null = null;
  let newestLink = -1;
  for (const l of s.links) {
    if (l.pr !== null && l.link > newestLink) {
      newest = { number: l.pr, url: l.url };
      newestLink = l.link;
    }
  }
  return newest;
}

/** The card one ticket draws, or `unknown` when the workspace has no ticket by that slug. */
export function ticketView(slug: string, subjects: readonly TableTicket[]): TicketView {
  const s = subjects.find((subject) => subject.slug === slug);
  if (s === undefined) {
    return { kind: "unknown", slug };
  }
  const pr = ownPr(s);
  let status: TicketStatus = "closed";
  if (s.closed === null) {
    status = pr === null ? "draft" : "pr";
  }
  return { kind: "ticket", pr, status, task: { id: s.id, slug: s.slug, title: s.title } };
}

/** An upgrade card's badge: waiting, running, failed, or done. */
export type UpgradeBadge = "upgrade" | "upgrading" | "failed" | "upgraded";

export type UpgradeRow =
  | { readonly kind: "unknown"; readonly slug: string }
  | {
      readonly kind: "ticket";
      readonly task: ChipTask;
      readonly closed: boolean;
      /** The pull request overlord recorded for it; null for none. */
      readonly pr: Pr | null;
    };

export type UpgradeView = {
  readonly badge: UpgradeBadge;
  readonly line: string;
  readonly rows: readonly UpgradeRow[];
  /** Whether Upgrade… is offered: an upgrade is available or failed. */
  readonly action: boolean;
};

function badgeOf(status: UpgradeStatus | null): UpgradeBadge {
  switch (status?.state) {
    case "running":
      return "upgrading";
    case "current":
      return "upgraded";
    case "failed":
      return "failed";
    default:
      return "upgrade";
  }
}

/** `tickets` is the count in the workspace's words: `4 tickets`. */
function upgradeLine(status: UpgradeStatus | null, badge: UpgradeBadge, tickets: string): string {
  if (status === null) {
    return tickets;
  }
  switch (badge) {
    case "upgrading": {
      const target = versionText(status.target);
      return status.requested_ts === null
        ? chatText("upgradeRunning", { target })
        : chatText("upgradeRunningSince", {
            target,
            time: clockTime(msOf(status.requested_ts)),
          });
    }
    case "upgraded":
      return chatText("upgradeCurrent", { version: versionText(status.installed) });
    case "failed":
      return chatText("upgradeFailed", {
        outcome: (status.outcome ?? "").replace(/^failed: /u, ""),
        target: versionText(status.target),
      });
    default:
      return status.target === null
        ? chatText("upgradeIdle", { installed: versionText(status.installed), tickets })
        : chatText("upgradeIdleTarget", {
            installed: versionText(status.installed),
            target: versionText(status.target),
            tickets,
          });
  }
}

/** The upgrade card: the named tickets, each open or closed, and the upgrade that brings them. */
export function upgradeView(
  slugs: readonly string[],
  subjects: readonly TableTicket[],
  status: UpgradeStatus | null,
  vocab: Vocab,
): UpgradeView {
  const rows = slugs.map((slug): UpgradeRow => {
    const s = subjects.find((subject) => subject.slug === slug);
    return s === undefined
      ? { kind: "unknown", slug }
      : {
          closed: s.closed !== null,
          kind: "ticket",
          pr: ownPr(s),
          task: { id: s.id, slug: s.slug, title: s.title },
        };
  });
  const badge = badgeOf(status);
  return {
    action: status?.state === "available" || status?.state === "failed",
    badge,
    line: upgradeLine(
      status,
      badge,
      `${slugs.length} ${word(vocab, "ticket", { count: slugs.length })}`,
    ),
    rows,
  };
}
