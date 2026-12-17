import { useDecideUserApproval, userApprovalsQuery } from "@overlord/api/approvals/approvals";
import type { UserApproval, UserApprovalState } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { approvalsText } from "./approvals.i18n";

/**
 * A verb that acts for the user (an admin merge, a rule, a guard setting…) that a session, a client token or the
 * bearer asked to run, as the Brief shows it: it ran nothing, and runs once only after the user approves it there.
 * overlordd decides what needs it and binds the approval to the exact call (`crates/overlord/src/approvals.rs`).
 */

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
  Record<
    UserApprovalState,
    {
      readonly word: Parameters<typeof approvalsText>[0];
      readonly tone: UserApprovalTone;
    }
  >
> = {
  approved: { tone: "ok", word: "statusApproved" },
  denied: { tone: "neutral", word: "statusDenied" },
  expired: { tone: "neutral", word: "statusExpired" },
  pending: { tone: "info", word: "statusPending" },
  used: { tone: "ok", word: "statusUsed" },
};

function requesterWords(approval: UserApproval): string {
  switch (approval.requester_kind) {
    case "session":
      return approval.requester;
    case "user":
      return approvalsText("clientToken");
    default:
      return approvalsText("bearer");
  }
}

function outcome(approval: UserApproval, requester: string): string | null {
  switch (approval.state) {
    case "pending":
      return null;
    case "approved":
      return approvalsText("approved", { requester });
    case "used":
      return approvalsText("used");
    case "denied":
      return approvalsText("denied");
    case "expired":
      return approvalsText("expired");
  }
}

/** One approval as its card shows it. */
export function userApprovalCardView(approval: UserApproval): UserApprovalCard {
  const requester = requesterWords(approval);
  const open = approval.state === "pending";
  return {
    command: `overlord ${approval.argv.join(" ")}`,
    id: approval.id,
    note: approvalsText("note"),
    open,
    outcome: outcome(approval, requester),
    requester,
    state: approval.state,
    status: { tone: STATUS[approval.state].tone, word: approvalsText(STATUS[approval.state].word) },
    title: open
      ? approvalsText("title", { verb: approval.verb })
      : `${approval.verb} #${approval.id}`,
    why: approval.why,
  };
}

/** The workspace whose approvals the Brief lists: its key and the names of its sessions. */
export type ApprovalsScope = {
  readonly project: string;
  readonly sessions: readonly string[];
};

/**
 * The approvals still waiting that the Brief lists, oldest first: the ones the workspace's sessions asked for, and
 * those a client token or the bearer asked for in the workspace (or naming none). An answered one leaves the Brief: what
 * came of it goes to the notifications (`approvalOutcomes`).
 */
export function userApprovalCards(
  approvals: readonly UserApproval[],
  scope: ApprovalsScope,
): UserApprovalCard[] {
  return approvals
    .filter((a) =>
      a.requester_kind === "session"
        ? scope.sessions.includes(a.requester)
        : a.workspace === scope.project || a.workspace === "",
    )
    .filter((a) => a.state === "pending")
    .sort((a, b) => a.id - b.id)
    .map(userApprovalCardView);
}

/** An answer overlordd refused or never answered, on the card it was for. */
export type UserApprovalFailure = { readonly id: number; readonly message: string };

/** A workspace's approval cards and the user's two answers. */
export function useUserApprovalCards(scope: ApprovalsScope) {
  const { data } = useQuery(userApprovalsQuery);
  const decide = useDecideUserApproval();
  const [deciding, setDeciding] = useState<number | null>(null);
  const [failure, setFailure] = useState<UserApprovalFailure | null>(null);
  const cards = userApprovalCards(data?.approvals ?? [], scope);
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
