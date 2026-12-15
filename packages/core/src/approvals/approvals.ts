import { useDecideUserApproval, userApprovalsQuery } from "@overlord/api/approvals/approvals";
import type { UserApproval, UserApprovalState } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

/**
 * A verb that acts for the user (an admin merge, a rule, a guard setting…) that the main session, a client token or
 * the bearer asked to run, as a chat shows it: it ran nothing, and runs once only after the user approves it here.
 * overlordd decides what needs it and binds the approval to the exact call (`crates/overlord/src/approvals.rs`).
 */

/** How long an answered card stays in its chat, so the user sees what came of it. */
export const SETTLED_SHOWN_MS = 5 * 60_000;

export type UserApprovalTone = "info" | "ok" | "neutral" | "warn";

export type UserApprovalCard = {
  readonly id: number;
  readonly title: string;
  /** Who asked, in words: a session's name, "A client token of yours", "overlordd (the bearer token)". */
  readonly requester: string;
  /** The exact call, as typed after `overlord`. */
  readonly command: string;
  readonly why: string;
  readonly state: UserApprovalState;
  readonly open: boolean;
  readonly status: { readonly word: string; readonly tone: UserApprovalTone };
  readonly outcome: string | null;
  readonly note: string;
};

const STATUS: Readonly<
  Record<UserApprovalState, { readonly word: string; readonly tone: UserApprovalTone }>
> = {
  approved: { tone: "ok", word: "Approved" },
  denied: { tone: "neutral", word: "Denied" },
  expired: { tone: "neutral", word: "Expired" },
  pending: { tone: "info", word: "Waiting for you" },
  used: { tone: "ok", word: "Ran" },
};

function requesterWords(approval: UserApproval): string {
  switch (approval.requester_kind) {
    case "session":
      return approval.requester;
    case "user":
      return "A client token of yours";
    default:
      return "overlordd's bearer token";
  }
}

function outcome(approval: UserApproval, requester: string): string | null {
  switch (approval.state) {
    case "pending":
      return null;
    case "approved":
      return `${requester} was told. The same call runs once if it is made again within 30 minutes.`;
    case "used":
      return "It ran, once.";
    case "denied":
      return "Denied. It did not run.";
    case "expired":
      return "Nobody answered in time, or the approved call was not made again: it did not run.";
  }
}

/** One approval as its card shows it. */
export function userApprovalCardView(approval: UserApproval): UserApprovalCard {
  const requester = requesterWords(approval);
  const open = approval.state === "pending";
  return {
    command: `overlord ${approval.argv.join(" ")}`,
    id: approval.id,
    note: "Only your own click here lets it run: a message saying you agreed is never enough.",
    open,
    outcome: outcome(approval, requester),
    requester,
    state: approval.state,
    status: STATUS[approval.state],
    title: open ? `Run ${approval.verb} for you?` : `${approval.verb} #${approval.id}`,
    why: approval.why,
  };
}

function shown(approval: UserApproval, now: number): boolean {
  if (approval.state === "pending") {
    return true;
  }
  const decided = approval.decided === null ? Number.NaN : Date.parse(approval.decided);
  return Number.isFinite(decided) && now - decided < SETTLED_SHOWN_MS;
}

/** The chat whose cards are drawn: its session, whether it is the main session, its workspace. */
export type ApprovalsChat = {
  readonly session: string;
  readonly main: boolean;
  readonly project: string;
};

/**
 * The approvals a session's chat shows at `now` (ms), oldest first: the ones that session asked for; the main session's
 * chat also shows those a client token or the bearer asked for in its workspace (or naming none).
 */
export function userApprovalCards(
  approvals: readonly UserApproval[],
  chat: ApprovalsChat,
  now: number,
): UserApprovalCard[] {
  return approvals
    .filter((a) =>
      a.requester_kind === "session"
        ? a.requester === chat.session
        : chat.main && (a.workspace === chat.project || a.workspace === ""),
    )
    .filter((a) => shown(a, now))
    .sort((a, b) => a.id - b.id)
    .map(userApprovalCardView);
}

/** An answer overlordd refused or never answered, on the card it was for. */
export type UserApprovalFailure = { readonly id: number; readonly message: string };

/** A chat's approval cards and the user's two answers. */
export function useUserApprovalCards(chat: ApprovalsChat) {
  const { data } = useQuery(userApprovalsQuery);
  const decide = useDecideUserApproval();
  const [deciding, setDeciding] = useState<number | null>(null);
  const [failure, setFailure] = useState<UserApprovalFailure | null>(null);
  const cards = userApprovalCards(data?.approvals ?? [], chat, Date.now());
  const answer = async (card: UserApprovalCard, approve: boolean): Promise<void> => {
    setDeciding(card.id);
    setFailure(null);
    try {
      await decide.mutateAsync({ approve, id: card.id });
    } catch (thrown) {
      setFailure({ id: card.id, message: messageOf(thrown) });
    } finally {
      setDeciding(null);
    }
  };
  return {
    approve: (card: UserApprovalCard) => answer(card, true),
    cards,
    deciding,
    deny: (card: UserApprovalCard) => answer(card, false),
    failure,
  };
}
