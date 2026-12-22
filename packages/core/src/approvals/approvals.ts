import { useDecideUserApproval, userApprovalsQuery } from "@overlord/api/approvals/approvals";
import type { UserApproval, UserApprovalState } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

/**
 * A verb that acts for the user (an admin merge, a rule, a guard setting…) that a session, a client token or the
 * bearer asked to run, as the Brief shows it: it ran nothing, and runs once only after the user approves it there.
 * overlordd decides what needs it and binds the approval to the exact call (`crates/overlord/src/approvals.rs`).
 *
 * A lens or a plugin asks too (`requester_kind` `lens` / `plugin`, verb `egress secret`): the first time it names a
 * secret for a host in an external call, it uses it only once the user allows it. Allowing is for good (overlordd
 * marks the row `used` at once); the lens's or plugin's Network list takes it back.
 */

export type UserApprovalTone = "info" | "ok" | "neutral" | "warn";

export type UserApprovalCard = {
  readonly id: number;
  readonly title: string;
  /** Who asked, in words: a session's name, "Lens weather", "A client token of yours", "overlordd (the bearer token)". */
  readonly requester: string;
  /** Display text only: redacted CLI arguments or a description of a secret egress request. */
  readonly command: string;
  readonly commandKind: "cli" | "egress";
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
  used: { tone: "info", word: "Consumed" },
};

/** Whether a lens or a plugin asked: to use a secret in its external calls, not to run a verb. */
const isEgress = (approval: UserApproval): boolean =>
  approval.requester_kind === "lens" || approval.requester_kind === "plugin";

/** An egress approval's state, in words: allowing it is for good, so it never "ran". */
const EGRESS_STATUS: Readonly<
  Record<UserApprovalState, { readonly word: string; readonly tone: UserApprovalTone }>
> = { ...STATUS, approved: { tone: "ok", word: "Allowed" }, used: { tone: "ok", word: "Allowed" } };

function requesterWords(approval: UserApproval): string {
  switch (approval.requester_kind) {
    case "session":
      return approval.requester;
    case "lens":
      return `Lens ${approval.requester}`;
    case "plugin":
      return `Plugin ${approval.requester}`;
    case "user":
      return "A client token of yours";
    default:
      return "overlordd's bearer token";
  }
}

/** What came of a lens's or plugin's ask for a secret; `approved` should not stay (overlordd marks it used). */
function egressOutcome(approval: UserApproval): string | null {
  switch (approval.state) {
    case "pending":
      return null;
    case "approved":
    case "used":
      return "Allowed: it uses this secret for this host from now on. Remove it from the lens's or plugin's Network list to stop it.";
    case "denied":
      return "Denied: it cannot use this secret for this host.";
    case "expired":
      return "Nobody answered in time: it did not use the secret.";
  }
}

function outcome(approval: UserApproval, requester: string): string | null {
  if (isEgress(approval)) {
    return egressOutcome(approval);
  }
  switch (approval.state) {
    case "pending":
      return null;
    case "approved":
      return `${requester} was told. The same call runs once if it is made again within 30 minutes.`;
    case "used":
      return "The one-time approval was consumed. The execution result is not known here.";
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
  const egress = isEgress(approval);
  let title = `${approval.verb} #${approval.id}`;
  if (open) {
    title = egress
      ? `Let ${approval.requester_kind} ${approval.requester} use a secret?`
      : `Run ${approval.verb} for you?`;
  }
  // Use JSON quoting for display boundaries, not for interpolation into a shell.
  const command = egress
    ? approval.argv.join(" ")
    : `overlord${approval.argv
        .map(
          (arg) => ` ${arg !== "" && !/[^a-zA-Z0-9_./:=@-]/.test(arg) ? arg : JSON.stringify(arg)}`,
        )
        .join("")}`;
  return {
    command,
    commandKind: egress ? "egress" : "cli",
    id: approval.id,
    note: egress
      ? "Only your own click here lets it use the secret: a message saying you agreed is never enough."
      : "Only your own click here lets it run: a message saying you agreed is never enough.",
    open,
    outcome: outcome(approval, requester),
    requester,
    state: approval.state,
    status: (egress ? EGRESS_STATUS : STATUS)[approval.state],
    title,
    why: approval.why,
  };
}

/** The workspace whose approvals the Brief lists: its key and the names of its sessions. */
export type ApprovalsScope = {
  readonly project: string;
  readonly sessions: readonly string[];
};

/**
 * The approvals still waiting that the Brief lists, oldest first: the ones the workspace's sessions asked for, those a
 * lens or plugin of the workspace asked for, and those a client token or the bearer asked for in the workspace (or
 * naming none). An answered one leaves the Brief: what came of it goes to the notifications (`approvalOutcomes`).
 */
export function userApprovalCards(
  approvals: readonly UserApproval[],
  scope: ApprovalsScope,
): UserApprovalCard[] {
  return approvals
    .filter((a) => {
      if (a.requester_kind === "session") {
        return scope.sessions.includes(a.requester);
      }
      return isEgress(a)
        ? a.workspace === scope.project
        : a.workspace === scope.project || a.workspace === "";
    })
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
