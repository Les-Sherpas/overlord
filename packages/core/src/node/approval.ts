import type { NodeApproval, NodeApprovalState } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { nodeApprovalsQuery, useDecideNodeApproval } from "@overlord/api/node/approvals";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

/**
 * A machine change a session on a node asks for, as its chat shows it (docs/design/distributed-overlord, README 9.1):
 * the exact command, why, and the command's digest an approval binds; Approve and Deny while it waits; then what came
 * of it. A script digest is the session's own claim, which nothing checks: the card says so. overlordd decides and the
 * node checks the command's digest (`crates/overlord/src/node/approval.rs`); this file only words it.
 */

/** How long a decided card stays in its chat, so the owner sees what came of it. */
export const SETTLED_SHOWN_MS = 5 * 60_000;
/** The digits of a digest the card shows; the whole digest is its title. */
export const DIGEST_SHOWN = 12;

export type ApprovalTone = "info" | "ok" | "neutral" | "warn";

export type Digest = { readonly full: string; readonly short: string };

export type ApprovalCardView = {
  /** `<node>/<request>`: unique across nodes. */
  readonly key: string;
  readonly node: string;
  readonly request: string;
  readonly nodeName: string;
  readonly session: string;
  readonly title: string;
  readonly command: string;
  readonly commandDigest: Digest;
  /** The session's claim of the script's digest: nothing checks it, only the command's digest is bound. */
  readonly scriptDigest: Digest | null;
  readonly why: string;
  readonly state: NodeApprovalState;
  /** Waiting for the owner: Approve shows, and Deny unless `deniable` is false. */
  readonly open: boolean;
  /** False once a run was sent that may have run (its send failed): only Approve again, which runs it at most once. */
  readonly deniable: boolean;
  readonly status: { readonly word: string; readonly tone: ApprovalTone };
  /** What came of a decision, in a sentence; null while it waits. */
  readonly outcome: string | null;
  /** Where it runs and that no secret travels: always shown. */
  readonly note: string;
};

function digest(full: string): Digest {
  return { full, short: full.slice(0, DIGEST_SHOWN) };
}

const STATUS: Readonly<
  Record<NodeApprovalState, { readonly word: string; readonly tone: ApprovalTone }>
> = {
  approved: { tone: "ok", word: "Approved" },
  approving: { tone: "info", word: "Sending" },
  cancelled: { tone: "neutral", word: "Password cancelled" },
  denied: { tone: "neutral", word: "Denied" },
  pending: { tone: "info", word: "Waiting for you" },
  refused: { tone: "warn", word: "Refused by the node" },
};

function outcome(state: NodeApprovalState, node: string): string | null {
  switch (state) {
    case "pending":
      return null;
    case "approving":
      return `Sending the approval to ${node}.`;
    case "approved":
      return `Sent to ${node}. It runs this exact command, and only if the command's digest still matches.`;
    case "denied":
      return "Denied. It will not run.";
    case "cancelled":
      return `It ran on ${node} and its password prompt there was cancelled: what needed the password did not run.`;
    case "refused":
      return `${node} refused it: the request was not waiting there (it ran, the node restarted) or the command was not the one approved. It did not run on this answer.`;
  }
}

/** One request as its card shows it. */
export function cardView(approval: NodeApproval): ApprovalCardView {
  const open = approval.state === "pending";
  return {
    command: approval.command,
    commandDigest: digest(approval.command_sha256),
    deniable: !approval.run_sent,
    key: `${approval.node}/${approval.request}`,
    node: approval.node,
    nodeName: approval.node_name,
    note: `Runs on ${approval.node_name}. If it needs your password, you type it on ${approval.node_name} itself, never here: Overlord never asks for it or carries it.`,
    open,
    outcome:
      open && approval.run_sent
        ? `The run was sent to ${approval.node_name} but not confirmed: it may have run. Approve again to resend it; it runs at most once.`
        : outcome(approval.state, approval.node_name),
    request: approval.request,
    scriptDigest: approval.script_sha256 === null ? null : digest(approval.script_sha256),
    session: approval.session,
    state: approval.state,
    status: STATUS[approval.state],
    title: open ? `Run a command on ${approval.node_name}?` : `Command on ${approval.node_name}`,
    why: approval.why,
  };
}

/** Whether a request still shows at `now` (ms): while it waits or is sent, and for `SETTLED_SHOWN_MS` after its decision. */
function shown(approval: NodeApproval, now: number): boolean {
  if (approval.state === "pending" || approval.state === "approving") {
    return true;
  }
  const decided = approval.decided === null ? Number.NaN : Date.parse(approval.decided);
  return Number.isFinite(decided) && now - decided < SETTLED_SHOWN_MS;
}

/** Session `session`'s requests that show at `now` (ms), oldest first. */
export function approvalCards(
  approvals: readonly NodeApproval[],
  session: string,
  now: number,
): ApprovalCardView[] {
  return approvals.filter((a) => a.session === session && shown(a, now)).map(cardView);
}

/** A decision overlordd refused or never answered, on the card it was for. */
export type ApprovalFailure = { readonly key: string; readonly message: string };

/**
 * Session `session`'s approval cards and the owner's two answers. An approval names the digest the card shows, so
 * the node runs only the command the owner read. `deciding` is the card whose answer is under way; `failure` says why
 * the last answer did not land (the card stays as it was, to answer again).
 */
export function useNodeApprovalCards(session: string) {
  const { data } = useQuery(nodeApprovalsQuery);
  const decide = useDecideNodeApproval();
  const [deciding, setDeciding] = useState<string | null>(null);
  const [failure, setFailure] = useState<ApprovalFailure | null>(null);
  const cards = approvalCards(data?.approvals ?? [], session, Date.now());
  const answer = async (card: ApprovalCardView, approve: boolean): Promise<void> => {
    setDeciding(card.key);
    setFailure(null);
    try {
      await decide.mutateAsync({
        answer: approve
          ? { commandSha256: card.commandDigest.full, decision: "approve" }
          : { decision: "deny" },
        approval: { node: card.node, request: card.request },
      });
    } catch (thrown) {
      setFailure({ key: card.key, message: messageOf(thrown) });
    } finally {
      setDeciding(null);
    }
  };
  return {
    approve: (card: ApprovalCardView) => answer(card, true),
    cards,
    deciding,
    deny: (card: ApprovalCardView) => answer(card, false),
    failure,
  };
}
